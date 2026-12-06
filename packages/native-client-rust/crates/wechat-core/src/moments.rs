//! Moments reads and writes. Idempotency receipts live in the account sidecar.
//! The post itself is not copied into a second settled store. A native account
//! reads through its owner. Writes still refuse before sending until that
//! request is implemented. The simulator keeps posts in memory.

use super::moments_memory::MomentsWire;
use super::moments_types::{
    check_moment_id, Moment, MomentCommentRequest, MomentPage, MomentQuery, PostMomentRequest,
};
use crate::Core;
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{Mutex, MutexGuard};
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

fn definite(error: &anyhow::Error) -> bool {
    error.downcast_ref::<MomentsProtocolUnavailable>().is_some()
        || [
            codes::MOMENTS_PROTOCOL_UNAVAILABLE,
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
        self.mutate(
            account,
            key,
            &MomentOp::Post { request: &request },
            |state, wire| wire.post(state, &request.text, &images, &request.visibility),
        )
    }

    /// Like a post.
    pub fn like_moment(&self, account: &str, key: &str, id: &str) -> Result<Moment> {
        check_moment_id(id)?;
        self.mutate(account, key, &MomentOp::Like { id }, |state, wire| {
            wire.like(state, id)
        })
    }

    /// Remove this account's like.
    pub fn unlike_moment(&self, account: &str, key: &str, id: &str) -> Result<Moment> {
        check_moment_id(id)?;
        self.mutate(account, key, &MomentOp::Unlike { id }, |state, wire| {
            wire.unlike(state, id)
        })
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
            |state, wire| wire.comment(state, id, &request.text, request.reply_to.as_deref()),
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
        apply: impl FnOnce(&wechat_protocol::AccountState, &dyn MomentsWire) -> Result<Moment>,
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
        self.write_receipt(
            account,
            &record,
            &MomentReceipt {
                hash: hash.clone(),
                state: ReceiptState::Pending,
            },
        )?;
        match apply(&state, self.moments_wire().as_ref()) {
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
