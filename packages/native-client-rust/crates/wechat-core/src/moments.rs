//! Moments reads and writes. Idempotency receipts live in the account sidecar.
//! The post itself is not copied into a second settled store. A native account
//! reads and writes through its owner. The simulator keeps posts in memory.
//! Writes are limited to eight per account per minute, in this process only.

use super::moments_memory::MomentsWire;
use super::moments_types::{
    check_moment_id, Moment, MomentCommentRequest, MomentPage, MomentQuery, MomentVisibilityMode,
    PostMomentRequest,
};
use crate::Core;
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use wechat_error::codes;
use wechat_protocol::moments::MomentsProtocolUnavailable;

const PREFIX: &str = "moment-op:";

#[derive(Serialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum MomentOp<'a> {
    Post {
        request: &'a PostMomentRequest,
    },
    Like {
        id: &'a str,
    },
    Unlike {
        id: &'a str,
    },
    Comment {
        id: &'a str,
        request: &'a MomentCommentRequest,
    },
    Delete {
        id: &'a str,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MomentReceipt {
    hash: String,
    state: ReceiptState,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
enum ReceiptState {
    Pending,
    Done { moment: Moment },
    Unknown,
}

fn gate() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|error| error.into_inner())
}

fn record_key(idempotency_key: &str) -> String {
    format!("{PREFIX}{:x}", Sha256::digest(idempotency_key.as_bytes()))
}

fn check_key(key: &str) -> Result<()> {
    ensure!(
        !key.is_empty()
            && key.len() <= 200
            && key
                .bytes()
                .all(|byte| byte.is_ascii_graphic() || byte == b' '),
        codes::INVALID_IDEMPOTENCY_KEY
    );
    Ok(())
}

const WRITE_LIMIT: u32 = 8;
const WRITE_WINDOW: Duration = Duration::from_secs(60);

struct WriteWindow {
    started: Instant,
    count: u32,
}

fn charge_write(account: &str) -> Result<()> {
    let mut windows = write_windows();
    let now = Instant::now();
    windows.retain(|_, window| now.duration_since(window.started) < WRITE_WINDOW);
    let window = windows.entry(account.to_owned()).or_insert(WriteWindow {
        started: now,
        count: 0,
    });
    if window.count >= WRITE_LIMIT {
        bail!(codes::MOMENTS_RATE_LIMITED);
    }
    window.count += 1;
    Ok(())
}

fn write_windows() -> MutexGuard<'static, BTreeMap<String, WriteWindow>> {
    static WINDOWS: Mutex<BTreeMap<String, WriteWindow>> = Mutex::new(BTreeMap::new());
    WINDOWS.lock().unwrap_or_else(|error| error.into_inner())
}

fn definite(error: &anyhow::Error) -> bool {
    error.downcast_ref::<MomentsProtocolUnavailable>().is_some()
        || wechat_protocol::moments::MomentsRejected::find(error).is_some()
        || wechat_protocol::ServiceRejected::find(error).is_some()
        || error.is::<wechat_protocol::NativeRequestNotSubmitted>()
        || [
            codes::MOMENTS_PROTOCOL_UNAVAILABLE,
            codes::MOMENTS_RATE_LIMITED,
            codes::MOMENTS_REJECTED,
            codes::MOMENTS_UPLOAD_FAILED,
            codes::MOMENTS_VISIBILITY_UNSUPPORTED,
            codes::MOMENT_NOT_FOUND,
            codes::MOMENT_COMMENT_NOT_FOUND,
            codes::INVALID_MOMENT_REQUEST,
            codes::INVALID_CURSOR,
            codes::AUTH_REQUIRED,
        ]
        .into_iter()
        .any(|code| code.is(error))
}

impl Core {
    /// The Moments implementation for this process. Native accounts get
    /// [`crate::moments_memory::UnavailableMoments`]; the simulator supplies its stand-in.
    pub fn moments_wire(&self) -> std::sync::Arc<dyn MomentsWire> {
        self.upstream.moments()
    }

    /// Posts this account can see.
    pub fn list_moments(&self, account: &str, query: MomentQuery) -> Result<MomentPage> {
        query.validate()?;
        if self.upstream.uses_account_owner() {
            return self.list_moments_live(account, query);
        }
        let state = self.account_state(account).context(codes::AUTH_REQUIRED)?;
        self.moments_wire().list(&state, &query)
    }

    /// One post this account can see.
    pub fn get_moment(&self, account: &str, id: &str) -> Result<Moment> {
        check_moment_id(id)?;
        if self.upstream.uses_account_owner() {
            return self.get_moment_live(account, id);
        }
        let state = self.account_state(account).context(codes::AUTH_REQUIRED)?;
        self.moments_wire().get(&state, id)
    }

    /// Publish a post. The same key and body return the original post.
    pub fn post_moment(
        &self,
        account: &str,
        key: &str,
        request: PostMomentRequest,
    ) -> Result<Moment> {
        let images = request.validate()?;
        if self.upstream.uses_account_owner()
            && matches!(
                request.visibility.mode,
                MomentVisibilityMode::ShareWith | MomentVisibilityMode::Exclude
            )
        {
            bail!(codes::MOMENTS_VISIBILITY_UNSUPPORTED);
        }
        self.mutate(
            account,
            key,
            &MomentOp::Post { request: &request },
            |core, state, wire| {
                if core.upstream.uses_account_owner() {
                    core.post_moment_live(account, &request.text, &images, &request.visibility)
                } else {
                    wire.post(state, &request.text, &images, &request.visibility)
                }
            },
        )
    }

    /// Like a post.
    pub fn like_moment(&self, account: &str, key: &str, id: &str) -> Result<Moment> {
        check_moment_id(id)?;
        self.mutate(account, key, &MomentOp::Like { id }, |core, state, wire| {
            if core.upstream.uses_account_owner() {
                core.like_moment_live(account, id)
            } else {
                wire.like(state, id)
            }
        })
    }

    /// Remove this account's like.
    pub fn unlike_moment(&self, account: &str, key: &str, id: &str) -> Result<Moment> {
        check_moment_id(id)?;
        self.mutate(
            account,
            key,
            &MomentOp::Unlike { id },
            |core, state, wire| {
                if core.upstream.uses_account_owner() {
                    core.unlike_moment_live(account, id)
                } else {
                    wire.unlike(state, id)
                }
            },
        )
    }

    /// Comment on a post, or reply when `request.reply_to` is set.
    pub fn comment_moment(
        &self,
        account: &str,
        key: &str,
        id: &str,
        request: MomentCommentRequest,
    ) -> Result<Moment> {
        check_moment_id(id)?;
        request.validate()?;
        self.mutate(
            account,
            key,
            &MomentOp::Comment {
                id,
                request: &request,
            },
            |core, state, wire| {
                if core.upstream.uses_account_owner() {
                    core.comment_moment_live(
                        account,
                        id,
                        &request.text,
                        request.reply_to.as_deref(),
                    )
                } else {
                    wire.comment(state, id, &request.text, request.reply_to.as_deref())
                }
            },
        )
    }

    /// Delete one of this account's posts. The same key returns the deleted post.
    pub fn delete_moment(&self, account: &str, key: &str, id: &str) -> Result<Moment> {
        check_moment_id(id)?;
        self.mutate(
            account,
            key,
            &MomentOp::Delete { id },
            |core, state, wire| {
                if core.upstream.uses_account_owner() {
                    core.delete_moment_live(account, id)
                } else {
                    wire.delete(state, id)
                }
            },
        )
    }

    /// The post a finished write returned for this idempotency key.
    pub fn moment_by_key(&self, account: &str, key: &str) -> Result<Moment> {
        check_key(key)?;
        self.store.account(account)?;
        let _guard = gate();
        match self.read_receipt(account, &record_key(key))? {
            Some(MomentReceipt {
                state: ReceiptState::Done { moment },
                ..
            }) => Ok(moment),
            Some(_) => bail!(codes::MOMENT_NEEDS_REVIEW),
            None => bail!(codes::NOT_FOUND),
        }
    }

    fn mutate(
        &self,
        account: &str,
        key: &str,
        op: &MomentOp<'_>,
        apply: impl FnOnce(&Self, &wechat_protocol::AccountState, &dyn MomentsWire) -> Result<Moment>,
    ) -> Result<Moment> {
        check_key(key)?;
        let state = self.account_state(account).context(codes::AUTH_REQUIRED)?;
        let hash = format!("{:x}", Sha256::digest(serde_json::to_vec(op)?));
        let record = record_key(key);
        let _guard = gate();
        if let Some(existing) = self.read_receipt(account, &record)? {
            ensure!(existing.hash == hash, codes::IDEMPOTENCY_CONFLICT);
            return match existing.state {
                ReceiptState::Done { moment } => Ok(moment),
                ReceiptState::Pending | ReceiptState::Unknown => bail!(codes::MOMENT_NEEDS_REVIEW),
            };
        }
        charge_write(account)?;
        self.write_receipt(
            account,
            &record,
            &MomentReceipt {
                hash: hash.clone(),
                state: ReceiptState::Pending,
            },
        )?;
        match apply(self, &state, self.moments_wire().as_ref()) {
            Ok(moment) => {
                self.write_receipt(
                    account,
                    &record,
                    &MomentReceipt {
                        hash,
                        state: ReceiptState::Done {
                            moment: moment.clone(),
                        },
                    },
                )?;
                Ok(moment)
            }
            Err(error) if definite(&error) => {
                self.store.clear_runtime(account, &record)?;
                Err(error)
            }
            Err(error) => {
                self.write_receipt(
                    account,
                    &record,
                    &MomentReceipt {
                        hash,
                        state: ReceiptState::Unknown,
                    },
                )?;
                Err(error)
            }
        }
    }

    fn read_receipt(&self, account: &str, key: &str) -> Result<Option<MomentReceipt>> {
        let Some(sealed) = self.store.runtime(account, key)? else {
            return Ok(None);
        };
        let plain = self.vault.open_record(account, key, &sealed)?;
        Ok(Some(serde_json::from_slice(&plain)?))
    }

    fn write_receipt(&self, account: &str, key: &str, receipt: &MomentReceipt) -> Result<()> {
        let sealed = self
            .vault
            .seal(account, key, &serde_json::to_vec(receipt)?)?;
        self.store.put_runtime(account, key, &sealed)
    }
}

#[cfg(test)]
mod write_limit {
    use super::charge_write;
    use wechat_error::codes;

    #[test]
    fn eight_writes_a_minute_then_the_next_is_refused() {
        let account = "moments-write-limit-synthetic";
        for _ in 0..8 {
            charge_write(account).unwrap();
        }
        let error = charge_write(account).unwrap_err();
        assert!(codes::MOMENTS_RATE_LIMITED.is(&error));
    }
}
