//! Native Moments writes. Text, names and media addresses are not logged.

use super::moments_live::to_moment;
use super::moments_types::{Moment, MomentImageBytes, MomentVisibility, MomentVisibilityMode};
use crate::Core;
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};
use wechat_error::codes;
use wechat_protocol::sns::{
    timeline_xml, UploadedImage, COMMENT_ACTION, DELETE_OP, LIKE_ACTION, UNLIKE_OP,
};

impl Core {
    pub(super) fn post_moment_live(
        &self,
        account: &str,
        text: &str,
        images: &[MomentImageBytes],
        visibility: &MomentVisibility,
    ) -> Result<Moment> {
        let private = match visibility.mode {
            MomentVisibilityMode::Private => true,
            MomentVisibilityMode::Friends => false,
            MomentVisibilityMode::ShareWith | MomentVisibilityMode::Exclude => {
                anyhow::bail!(codes::MOMENTS_VISIBILITY_UNSUPPORTED)
            }
        };
        let uploaded = self.upload_images(account, images)?;
        let pairs: Vec<(String, String)> = uploaded
            .iter()
            .map(|image| {
                let thumb = if image.thumb_url.is_empty() {
                    image.url.clone()
                } else {
                    image.thumb_url.clone()
                };
                (image.url.clone(), thumb)
            })
            .collect();
        let xml = timeline_xml(text, private, &pairs);
        let client_id = post_client_id(text, private, images);
        let mut state = self.account_state(account).context(codes::AUTH_REQUIRED)?;
        let post = self.native_request(account, &mut state, async move |request| {
            request.post_moments(&xml, private, &client_id).await
        })?;
        to_moment(post).context(codes::MOMENT_NEEDS_REVIEW)
    }

    pub(super) fn like_moment_live(&self, account: &str, id: &str) -> Result<Moment> {
        self.react(account, id, LIKE_ACTION, "", 0)?;
        self.reread(account, id)
    }

    pub(super) fn unlike_moment_live(&self, account: &str, id: &str) -> Result<Moment> {
        self.operate(account, id, UNLIKE_OP)?;
        self.reread(account, id)
    }

    pub(super) fn comment_moment_live(
        &self,
        account: &str,
        id: &str,
        text: &str,
        reply_to: Option<&str>,
    ) -> Result<Moment> {
        let reply = match reply_to {
            None => 0,
            Some(reply) => reply.parse().context(codes::INVALID_MOMENT_REQUEST)?,
        };
        self.react(account, id, COMMENT_ACTION, text, reply)?;
        self.reread(account, id)
    }

    pub(super) fn delete_moment_live(&self, account: &str, id: &str) -> Result<Moment> {
        let moment = self.get_moment_live(account, id)?;
        let state = self.account_state(account).context(codes::AUTH_REQUIRED)?;
        anyhow::ensure!(
            moment.author_id == state.own_username,
            codes::INVALID_MOMENT_REQUEST
        );
        self.operate(account, id, DELETE_OP)?;
        Ok(moment)
    }

    fn upload_images(
        &self,
        account: &str,
        images: &[MomentImageBytes],
    ) -> Result<Vec<UploadedImage>> {
        let mut uploaded = Vec::with_capacity(images.len());
        for image in images {
            let bytes = image.bytes.clone();
            let client_id = image.sha256.clone();
            let mut state = self.account_state(account).context(codes::AUTH_REQUIRED)?;
            uploaded.push(
                self.native_request(account, &mut state, async move |request| {
                    request.upload_moments_image(&bytes, &client_id).await
                })?,
            );
        }
        Ok(uploaded)
    }

    fn react(&self, account: &str, id: &str, action: u64, text: &str, reply: u64) -> Result<()> {
        let parsed = id.parse::<u64>().context(codes::INVALID_MOMENT_REQUEST)?;
        let text = text.to_owned();
        let created_at = unix_now();
        let mut state = self.account_state(account).context(codes::AUTH_REQUIRED)?;
        self.native_request(account, &mut state, async move |request| {
            request
                .comment_on_moment(parsed, action, &text, reply, created_at)
                .await
        })
    }

    fn operate(&self, account: &str, id: &str, op_type: u64) -> Result<()> {
        let parsed = id.parse::<u64>().context(codes::INVALID_MOMENT_REQUEST)?;
        let mut state = self.account_state(account).context(codes::AUTH_REQUIRED)?;
        self.native_request(account, &mut state, async move |request| {
            request.operate_on_moment(parsed, op_type).await
        })
    }

    fn reread(&self, account: &str, id: &str) -> Result<Moment> {
        self.get_moment_live(account, id)
            .map_err(|_| anyhow::anyhow!(codes::MOMENT_NEEDS_REVIEW))
    }
}

fn post_client_id(text: &str, private: bool, images: &[MomentImageBytes]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher.update([u8::from(private)]);
    for image in images {
        hasher.update(image.sha256.as_bytes());
    }
    format!("{:x}", hasher.finalize())
        .chars()
        .take(32)
        .collect()
}

fn unix_now() -> u32 {
    u32::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0),
    )
    .unwrap_or(u32::MAX)
}
