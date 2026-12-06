//! In-memory Moments stand-in. It is not a WeChat SNS codec: it keeps posts in
//! this process so the simulator and tests can exercise the same API.

use super::moments_types::{
    check_moment_id, comment_id, is_username, Moment, MomentComment, MomentImage, MomentImageBytes,
    MomentLike, MomentPage, MomentQuery, MomentVisibility,
};
use anyhow::{bail, Result};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use wechat_error::codes;
use wechat_protocol::AccountState;

/// Operations a Moments implementation performs for one signed-in account.
///
/// Native reads and writes go through the account owner, not this trait.
/// [`UnavailableMoments`] reports [`wechat_protocol::moments::unavailable`] and
/// submits nothing. The local stand-in is [`MemoryMoments`].
pub trait MomentsWire: Send + Sync {
    /// Posts this account can see, newest first.
    fn list(&self, state: &AccountState, query: &MomentQuery) -> Result<MomentPage>;
    /// One post, when this account can see it.
    fn get(&self, state: &AccountState, id: &str) -> Result<Moment>;
    /// Publish a post as this account.
    fn post(
        &self,
        state: &AccountState,
        text: &str,
        images: &[MomentImageBytes],
        visibility: &MomentVisibility,
    ) -> Result<Moment>;
    /// Like a visible post. Liking again leaves the post unchanged.
    fn like(&self, state: &AccountState, id: &str) -> Result<Moment>;
    /// Remove this account's like. Missing likes are left unchanged.
    fn unlike(&self, state: &AccountState, id: &str) -> Result<Moment>;
    /// Comment on a visible post, or reply to one of its comments.
    fn comment(
        &self,
        state: &AccountState,
        id: &str,
        text: &str,
        reply_to: Option<&str>,
    ) -> Result<Moment>;
    /// Delete one of this account's posts. The default submits nothing.
    fn delete(&self, state: &AccountState, id: &str) -> Result<Moment> {
        let _ = (state, id);
        Err(wechat_protocol::moments::unavailable())
    }
}

/// Native Moments codec. Every call fails before any network write.
#[derive(Debug, Default)]
pub struct UnavailableMoments;

impl MomentsWire for UnavailableMoments {
    fn list(&self, _: &AccountState, _: &MomentQuery) -> Result<MomentPage> {
        Err(wechat_protocol::moments::unavailable())
    }
    fn get(&self, _: &AccountState, _: &str) -> Result<Moment> {
        Err(wechat_protocol::moments::unavailable())
    }
    fn post(
        &self,
        _: &AccountState,
        _: &str,
        _: &[MomentImageBytes],
        _: &MomentVisibility,
    ) -> Result<Moment> {
        Err(wechat_protocol::moments::unavailable())
    }
    fn like(&self, _: &AccountState, _: &str) -> Result<Moment> {
        Err(wechat_protocol::moments::unavailable())
    }
    fn unlike(&self, _: &AccountState, _: &str) -> Result<Moment> {
        Err(wechat_protocol::moments::unavailable())
    }
    fn comment(&self, _: &AccountState, _: &str, _: &str, _: Option<&str>) -> Result<Moment> {
        Err(wechat_protocol::moments::unavailable())
    }
}

#[derive(Debug)]
struct Stored {
    moment: Moment,
    images: Vec<Vec<u8>>,
}

/// Process-local Moments posts, shared by every clone of the upstream that holds it.
#[derive(Debug)]
pub struct MemoryMoments {
    posts: Mutex<BTreeMap<String, Stored>>,
    next: AtomicU64,
}

impl Default for MemoryMoments {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryMoments {
    /// An empty stand-in.
    pub fn new() -> Self {
        Self {
            posts: Mutex::new(BTreeMap::new()),
            next: AtomicU64::new(1),
        }
    }

    /// Byte length of one stored image. The API returns the hash and size, not the bytes.
    pub fn image_len(&self, id: &str, index: usize) -> Option<usize> {
        self.lock().ok()?.get(id)?.images.get(index).map(Vec::len)
    }

    /// Insert a post as another person would have published it. The stand-in
    /// has no friend list and no sync feed; tests use this to place a post.
    pub fn insert(&self, moment: Moment) -> Result<()> {
        check_moment_id(&moment.id)?;
        anyhow::ensure!(
            is_username(&moment.author_id),
            codes::INVALID_MOMENT_REQUEST
        );
        moment.visibility.validate()?;
        let mut posts = self.lock()?;
        if posts.contains_key(&moment.id) {
            bail!(codes::INVALID_MOMENT_REQUEST);
        }
        posts.insert(
            moment.id.clone(),
            Stored {
                moment,
                images: Vec::new(),
            },
        );
        Ok(())
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, BTreeMap<String, Stored>>> {
        self.posts
            .lock()
            .map_err(|_| anyhow::anyhow!(codes::MOMENT_NEEDS_REVIEW))
    }

    fn fresh(&self, prefix: char) -> String {
        format!("{prefix}{:016x}", self.next.fetch_add(1, Ordering::Relaxed))
    }

    fn require<'a>(
        posts: &'a mut BTreeMap<String, Stored>,
        viewer: &str,
        id: &str,
    ) -> Result<&'a mut Stored> {
        let visible = posts.get(id).is_some_and(|stored| {
            stored
                .moment
                .visibility
                .allows(&stored.moment.author_id, viewer)
        });
        if !visible {
            bail!(codes::MOMENT_NOT_FOUND);
        }
        Ok(posts.get_mut(id).expect("post was present"))
    }
}

impl MomentsWire for MemoryMoments {
    fn list(&self, state: &AccountState, query: &MomentQuery) -> Result<MomentPage> {
        let limit = query.validate()?;
        let posts = self.lock()?;
        let viewer = state.own_username.as_str();
        let items = visible(&posts, viewer)
            .into_iter()
            .filter(|moment| {
                query
                    .username
                    .as_ref()
                    .is_none_or(|name| &moment.author_id == name)
            })
            .cloned()
            .collect();
        drop(posts);
        page(items, query.cursor.as_deref(), limit)
    }

    fn get(&self, state: &AccountState, id: &str) -> Result<Moment> {
        check_moment_id(id)?;
        let posts = self.lock()?;
        visible(&posts, &state.own_username)
            .into_iter()
            .find(|moment| moment.id == id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!(codes::MOMENT_NOT_FOUND))
    }

    fn post(
        &self,
        state: &AccountState,
        text: &str,
        images: &[MomentImageBytes],
        visibility: &MomentVisibility,
    ) -> Result<Moment> {
        anyhow::ensure!(is_username(&state.own_username), codes::AUTH_REQUIRED);
        let moment = Moment {
            id: self.fresh('m'),
            author_id: state.own_username.clone(),
            text: text.to_owned(),
            images: images
                .iter()
                .map(|image| MomentImage {
                    id: self.fresh('i'),
                    content_type: image.content_type.clone(),
                    byte_length: image.bytes.len() as u64,
                    sha256: image.sha256.clone(),
                    url: None,
                    thumb_url: None,
                })
                .collect(),
            visibility: visibility.clone(),
            created_at: unix_now(),
            likes: Vec::new(),
            comments: Vec::new(),
        };
        let stored_images = images.iter().map(|image| image.bytes.clone()).collect();
        self.lock()?.insert(
            moment.id.clone(),
            Stored {
                moment: moment.clone(),
                images: stored_images,
            },
        );
        Ok(moment)
    }

    fn like(&self, state: &AccountState, id: &str) -> Result<Moment> {
        let mut posts = self.lock()?;
        let moment = &mut Self::require(&mut posts, &state.own_username, id)?.moment;
        if !moment
            .likes
            .iter()
            .any(|like| like.user_id == state.own_username)
        {
            moment.likes.push(MomentLike {
                user_id: state.own_username.clone(),
                created_at: unix_now(),
            });
        }
        Ok(moment.clone())
    }

    fn unlike(&self, state: &AccountState, id: &str) -> Result<Moment> {
        let mut posts = self.lock()?;
        let moment = &mut Self::require(&mut posts, &state.own_username, id)?.moment;
        moment
            .likes
            .retain(|like| like.user_id != state.own_username);
        Ok(moment.clone())
    }

    fn comment(
        &self,
        state: &AccountState,
        id: &str,
        text: &str,
        reply_to: Option<&str>,
    ) -> Result<Moment> {
        let new_id = self.fresh('c');
        let mut posts = self.lock()?;
        let moment = &mut Self::require(&mut posts, &state.own_username, id)?.moment;
        if let Some(reply) = reply_to {
            anyhow::ensure!(comment_id(reply), codes::INVALID_MOMENT_REQUEST);
            anyhow::ensure!(
                moment.comments.iter().any(|comment| comment.id == reply),
                codes::MOMENT_COMMENT_NOT_FOUND
            );
        }
        moment.comments.push(MomentComment {
            id: new_id,
            user_id: state.own_username.clone(),
            text: text.to_owned(),
            reply_to: reply_to.map(str::to_owned),
            created_at: unix_now(),
        });
        Ok(moment.clone())
    }

    fn delete(&self, state: &AccountState, id: &str) -> Result<Moment> {
        let mut posts = self.lock()?;
        let moment = {
            let stored = Self::require(&mut posts, &state.own_username, id)?;
            anyhow::ensure!(
                stored.moment.author_id == state.own_username,
                codes::INVALID_MOMENT_REQUEST
            );
            stored.moment.clone()
        };
        posts.remove(id);
        Ok(moment)
    }
}

fn visible<'a>(posts: &'a BTreeMap<String, Stored>, viewer: &str) -> Vec<&'a Moment> {
    posts
        .values()
        .filter(|stored| {
            stored
                .moment
                .visibility
                .allows(&stored.moment.author_id, viewer)
        })
        .map(|stored| &stored.moment)
        .collect()
}

fn page(mut items: Vec<Moment>, cursor: Option<&str>, limit: usize) -> Result<MomentPage> {
    items.sort_by(|left, right| {
        right
            .created_at
            .cmp(&left.created_at)
            .then(right.id.cmp(&left.id))
    });
    if let Some(cursor) = cursor {
        let index = items
            .iter()
            .position(|item| item.id == cursor)
            .ok_or_else(|| anyhow::anyhow!(codes::INVALID_CURSOR))?;
        items = items.split_off(index + 1);
    }
    let next_cursor = (items.len() > limit).then(|| items[limit - 1].id.clone());
    items.truncate(limit);
    Ok(MomentPage { items, next_cursor })
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
