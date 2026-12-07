//! Native Moments reads. The account owner performs the request. Post text,
//! usernames and media addresses are returned to the caller and are not logged.

use super::moments_types::{
    Moment, MomentComment, MomentImage, MomentLike, MomentPage, MomentQuery, MomentVisibility,
    MomentVisibilityMode,
};
use crate::Core;
use anyhow::{Context, Result};
use wechat_error::codes;
use wechat_protocol::sns::{SnsComment, SnsImage, SnsLike, SnsPage, SnsPost};

impl Core {
    pub(super) fn list_moments_live(
        &self,
        account: &str,
        query: MomentQuery,
    ) -> Result<MomentPage> {
        let limit = query.validate()?;
        let max_id = cursor_id(query.cursor.as_deref())?;
        let mut state = self.account_state(account).context(codes::AUTH_REQUIRED)?;
        let username = query.username.clone();
        let page = self.native_request(account, &mut state, async move |request| {
            if let Some(username) = username.as_deref() {
                request.read_moments_user_page(username, max_id).await
            } else {
                request.read_moments_timeline(max_id).await
            }
        })?;
        Ok(to_page(page, max_id, limit))
    }

    pub(super) fn get_moment_live(&self, account: &str, id: &str) -> Result<Moment> {
        let parsed = id.parse::<u64>().context(codes::INVALID_MOMENT_REQUEST)?;
        let mut state = self.account_state(account).context(codes::AUTH_REQUIRED)?;
        let post = self.native_request(account, &mut state, async move |request| {
            request.read_moments_object(parsed).await
        })?;
        to_moment(post).context(codes::MOMENT_NOT_FOUND)
    }
}

fn cursor_id(cursor: Option<&str>) -> Result<u64> {
    match cursor {
        None => Ok(0),
        Some(cursor) => cursor.parse().context(codes::INVALID_CURSOR),
    }
}

fn to_page(page: SnsPage, max_id: u64, limit: usize) -> MomentPage {
    let mut items: Vec<Moment> = page
        .items
        .into_iter()
        .filter_map(|post| to_moment(post).ok())
        .filter(|moment| older(moment, max_id))
        .collect();
    items.sort_by_key(|moment| std::cmp::Reverse(post_order(moment)));
    items.truncate(limit);
    // The service does not say that this page is the last one. The next read
    // uses the oldest id here; an empty following page is the end.
    let next_cursor = items.last().map(|moment| moment.id.clone());
    MomentPage { items, next_cursor }
}

fn older(moment: &Moment, max_id: u64) -> bool {
    max_id == 0 || moment.id.parse::<u64>().is_ok_and(|id| id < max_id)
}

fn post_order(moment: &Moment) -> (i64, u64) {
    (moment.created_at, moment.id.parse().unwrap_or(0))
}

pub(crate) fn to_moment(post: SnsPost) -> Result<Moment> {
    anyhow::ensure!(
        super::moments_types::check_moment_id(&post.id.to_string()).is_ok(),
        codes::INVALID_MOMENT_REQUEST
    );
    Ok(Moment {
        id: post.id.to_string(),
        author_id: post.username,
        text: post.text,
        images: post.images.into_iter().map(image).collect(),
        visibility: MomentVisibility {
            mode: if post.private {
                MomentVisibilityMode::Private
            } else {
                MomentVisibilityMode::Friends
            },
            usernames: Vec::new(),
        },
        created_at: i64::from(post.created_at),
        likes: {
            let mut likes: Vec<MomentLike> = post.likes.into_iter().map(like).collect();
            likes.sort_by_key(|item| item.created_at);
            likes
        },
        comments: {
            let mut comments: Vec<MomentComment> =
                post.comments.into_iter().filter_map(comment).collect();
            comments.sort_by_key(|item| (item.created_at, item.id.clone()));
            comments
        },
    })
}

fn image(image: SnsImage) -> MomentImage {
    MomentImage {
        id: image.id,
        content_type: image.content_type,
        byte_length: 0,
        sha256: String::new(),
        url: Some(image.url),
        thumb_url: (!image.thumb_url.is_empty()).then_some(image.thumb_url),
    }
}

fn like(like: SnsLike) -> MomentLike {
    MomentLike {
        user_id: like.username,
        created_at: i64::from(like.created_at),
    }
}

fn comment(comment: SnsComment) -> Option<MomentComment> {
    let id = comment.id.to_string();
    if super::moments_types::check_moment_id(&id).is_err() {
        return None;
    }
    let reply_to = comment.reply_to.and_then(|reply| {
        let reply = reply.to_string();
        super::moments_types::check_moment_id(&reply)
            .is_ok()
            .then_some(reply)
    });
    Some(MomentComment {
        id,
        user_id: comment.username,
        text: comment.text,
        reply_to,
        created_at: i64::from(comment.created_at),
    })
}
