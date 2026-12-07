//! Moments request and response types. These describe the operation the API
//! accepts. They are not an SNS wire layout.

use anyhow::{bail, ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;
use wechat_error::codes;

pub(crate) const MAX_TEXT_BYTES: usize = 10_000;
pub(crate) const MAX_COMMENT_BYTES: usize = 1_000;
pub(crate) const MAX_IMAGES: usize = 9;
pub(crate) const MAX_IMAGE_BYTES: usize = 1024 * 1024;
const MAX_NAMES: usize = 50;
const MAX_NAME_BYTES: usize = 256;

/// Who can see a Moments post.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub enum MomentVisibilityMode {
    /// Friends. The local stand-in treats every viewer as a friend.
    Friends,
    /// Only the author. This is the default for a new post.
    #[default]
    Private,
    /// Only the named usernames, and the author.
    ShareWith,
    /// Friends except the named usernames.
    Exclude,
}

/// Visibility of one post. `usernames` is required for `shareWith` and `exclude`,
/// and must be empty otherwise.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MomentVisibility {
    /// `friends`, `private`, `shareWith` or `exclude`. Defaults to `private`.
    #[serde(default)]
    pub mode: MomentVisibilityMode,
    /// Usernames for `shareWith` and `exclude`. Empty for `friends` and `private`.
    #[serde(default)]
    pub usernames: Vec<String>,
}

impl Default for MomentVisibility {
    fn default() -> Self {
        Self {
            mode: MomentVisibilityMode::Private,
            usernames: Vec::new(),
        }
    }
}

/// One image on a post, without the bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MomentImage {
    /// Image id, stable for this post.
    pub id: String,
    /// `image/jpeg`, `image/png` or `image/webp`.
    pub content_type: String,
    /// Decoded size in bytes.
    #[ts(type = "number")]
    pub byte_length: u64,
    /// Lowercase hex SHA-256 of the decoded bytes. Empty when the image is only a remote reference.
    pub sha256: String,
    /// Remote image address. Absent when this process stored the bytes itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub url: Option<String>,
    /// Smaller preview address, when the service sent one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub thumb_url: Option<String>,
}

/// One like on a post.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MomentLike {
    /// Username of the account that liked the post.
    pub user_id: String,
    /// When the like was recorded, as Unix seconds.
    #[ts(type = "number")]
    pub created_at: i64,
}

/// One comment or reply on a post.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MomentComment {
    /// Comment id, stable for this post.
    pub id: String,
    /// Username of the account that wrote the comment.
    pub user_id: String,
    /// Comment text.
    pub text: String,
    /// The comment this one replies to, when it is a reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reply_to: Option<String>,
    /// When the comment was recorded, as Unix seconds.
    #[ts(type = "number")]
    pub created_at: i64,
}

/// One Moments post as the API returns it. Image bytes are not included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Moment {
    /// Post id. Pass it back unchanged to like, unlike or comment.
    pub id: String,
    /// Username of the author.
    pub author_id: String,
    /// Post text. Empty when the post is images only.
    pub text: String,
    /// Images, in the order they were published.
    pub images: Vec<MomentImage>,
    /// Who can see the post.
    pub visibility: MomentVisibility,
    /// When the post was published, as Unix seconds.
    #[ts(type = "number")]
    pub created_at: i64,
    /// Likes, oldest first.
    pub likes: Vec<MomentLike>,
    /// Comments and replies, oldest first.
    pub comments: Vec<MomentComment>,
}

/// A page of Moments posts, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MomentPage {
    /// Posts on this page.
    pub items: Vec<Moment>,
    /// Pass as `cursor` to read the next, older page. Absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub next_cursor: Option<String>,
}

/// Which posts to list.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MomentQuery {
    /// List this person's posts. Omit for the timeline of posts this account can see.
    #[serde(default)]
    #[ts(optional)]
    pub username: Option<String>,
    /// Continue after this post id, from the previous page's `nextCursor`.
    #[serde(default)]
    #[ts(optional)]
    pub cursor: Option<String>,
    /// How many posts to return, from 1 to 50. Defaults to 20.
    #[serde(default)]
    #[ts(optional)]
    pub limit: Option<u32>,
}

/// An image to publish, as standard base64.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MomentImageInput {
    /// `image/jpeg`, `image/png` or `image/webp`.
    pub content_type: String,
    /// Standard base64 of the image, at most 1 MiB decoded. No `data:` prefix.
    pub data_base64: String,
}

/// A new Moments post. Provide text, images, or both.
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PostMomentRequest {
    /// Post text, at most 10,000 bytes. Required when `images` is empty.
    #[serde(default)]
    pub text: String,
    /// Up to 9 images, in display order.
    #[serde(default)]
    pub images: Vec<MomentImageInput>,
    /// Who can see the post. Defaults to only the author.
    #[serde(default)]
    pub visibility: MomentVisibility,
}

/// A comment, or a reply when `replyTo` is set.
#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MomentCommentRequest {
    /// Comment text, at most 1,000 bytes.
    pub text: String,
    /// Comment id to reply to, on the same post.
    #[serde(default)]
    #[ts(optional)]
    pub reply_to: Option<String>,
}

/// One image a preview would send. Bytes and addresses are not included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MomentImagePreview {
    /// `image/jpeg`, `image/png` or `image/webp`.
    pub content_type: String,
    /// Decoded size in bytes.
    #[ts(type = "number")]
    pub byte_length: u64,
    /// Pixel width, when the file header states it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub width: Option<u32>,
    /// Pixel height, when the file header states it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub height: Option<u32>,
}

/// What a post would send. No image bytes, text or remote address.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MomentPostPreview {
    /// How many images passed validation, in the order they would be uploaded.
    #[ts(type = "number")]
    pub image_count: u32,
    /// Who would see the post.
    pub visibility: MomentVisibility,
    /// One entry per image, in publish order.
    pub images: Vec<MomentImagePreview>,
}

/// Decoded image bytes ready for a Moments implementation.
#[derive(Clone, Debug)]
pub struct MomentImageBytes {
    /// `image/jpeg`, `image/png` or `image/webp`.
    pub content_type: String,
    /// Decoded image bytes.
    pub bytes: Vec<u8>,
    /// Lowercase hex SHA-256 of `bytes`.
    pub sha256: String,
}

pub(crate) fn moment_id(value: &str) -> bool {
    stand_in_id(value, b'm') || sns_id(value)
}

pub(crate) fn comment_id(value: &str) -> bool {
    stand_in_id(value, b'c') || sns_id(value)
}

fn stand_in_id(value: &str, prefix: u8) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 17
        && bytes[0] == prefix
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// A service post or comment id: decimal, no leading zero, at most 20 digits.
fn sns_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 20
        && bytes[0] != b'0'
        && bytes.iter().all(|byte| byte.is_ascii_digit())
        && value.parse::<u64>().is_ok()
}

pub(crate) fn is_username(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_NAME_BYTES
        && !value.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn plain_text(value: &str, max: usize) -> Result<()> {
    ensure!(
        value.len() <= max
            && !value
                .chars()
                .any(|c| c.is_control() && c != '\n' && c != '\t'),
        codes::INVALID_MOMENT_REQUEST
    );
    Ok(())
}

impl MomentVisibility {
    pub(crate) fn validate(&self) -> Result<()> {
        let named = matches!(
            self.mode,
            MomentVisibilityMode::ShareWith | MomentVisibilityMode::Exclude
        );
        ensure!(
            if named {
                (1..=MAX_NAMES).contains(&self.usernames.len())
            } else {
                self.usernames.is_empty()
            },
            codes::INVALID_MOMENT_REQUEST
        );
        ensure!(
            self.usernames.iter().all(|name| is_username(name)),
            codes::INVALID_MOMENT_REQUEST
        );
        let mut sorted = self.usernames.clone();
        sorted.sort();
        sorted.dedup();
        ensure!(
            sorted.len() == self.usernames.len(),
            codes::INVALID_MOMENT_REQUEST
        );
        Ok(())
    }

    pub(crate) fn allows(&self, author: &str, viewer: &str) -> bool {
        if author == viewer {
            return true;
        }
        match self.mode {
            MomentVisibilityMode::Friends => true,
            MomentVisibilityMode::Private => false,
            MomentVisibilityMode::ShareWith => self.usernames.iter().any(|name| name == viewer),
            MomentVisibilityMode::Exclude => !self.usernames.iter().any(|name| name == viewer),
        }
    }
}

impl MomentQuery {
    pub(crate) fn validate(&self) -> Result<usize> {
        if let Some(username) = &self.username {
            ensure!(is_username(username), codes::INVALID_MOMENT_REQUEST);
        }
        if let Some(cursor) = &self.cursor {
            ensure!(moment_id(cursor), codes::INVALID_CURSOR);
        }
        match self.limit {
            None => Ok(20),
            Some(limit) if (1..=50).contains(&limit) => Ok(limit as usize),
            Some(_) => bail!(codes::INVALID_MOMENT_REQUEST),
        }
    }
}

impl PostMomentRequest {
    pub(crate) fn validate(&self) -> Result<Vec<MomentImageBytes>> {
        plain_text(&self.text, MAX_TEXT_BYTES)?;
        let images = decode_images(&self.images)?;
        ensure!(
            !self.text.trim().is_empty() || !images.is_empty(),
            codes::INVALID_MOMENT_REQUEST
        );
        self.visibility.validate()?;
        Ok(images)
    }

    /// Validate the post and describe its images. This does not upload or publish.
    pub fn preview(&self) -> Result<MomentPostPreview> {
        let images = self.validate()?;
        let described = images
            .iter()
            .map(|image| {
                let size = image_size(&image.content_type, &image.bytes);
                MomentImagePreview {
                    content_type: image.content_type.clone(),
                    byte_length: image.bytes.len() as u64,
                    width: size.map(|(width, _)| width),
                    height: size.map(|(_, height)| height),
                }
            })
            .collect();
        Ok(MomentPostPreview {
            image_count: u32::try_from(images.len()).unwrap_or(u32::MAX),
            visibility: self.visibility.clone(),
            images: described,
        })
    }
}

impl MomentCommentRequest {
    pub(crate) fn validate(&self) -> Result<()> {
        plain_text(&self.text, MAX_COMMENT_BYTES)?;
        ensure!(!self.text.trim().is_empty(), codes::INVALID_MOMENT_REQUEST);
        if let Some(reply) = &self.reply_to {
            ensure!(comment_id(reply), codes::INVALID_MOMENT_REQUEST);
        }
        Ok(())
    }
}

pub(crate) fn decode_images(images: &[MomentImageInput]) -> Result<Vec<MomentImageBytes>> {
    ensure!(images.len() <= MAX_IMAGES, codes::INVALID_MOMENT_REQUEST);
    images.iter().map(decode_image).collect()
}

fn decode_image(image: &MomentImageInput) -> Result<MomentImageBytes> {
    ensure!(
        matches!(
            image.content_type.as_str(),
            "image/jpeg" | "image/png" | "image/webp"
        ) && !image.data_base64.starts_with("data:"),
        codes::INVALID_MOMENT_REQUEST
    );
    let bytes = STANDARD
        .decode(image.data_base64.as_bytes())
        .map_err(|_| anyhow::anyhow!(codes::INVALID_MOMENT_REQUEST))?;
    ensure!(
        !bytes.is_empty() && bytes.len() <= MAX_IMAGE_BYTES && magic(&image.content_type, &bytes),
        codes::INVALID_MOMENT_REQUEST
    );
    let sha256 = format!("{:x}", Sha256::digest(&bytes));
    Ok(MomentImageBytes {
        content_type: image.content_type.clone(),
        bytes,
        sha256,
    })
}

fn magic(content_type: &str, bytes: &[u8]) -> bool {
    match content_type {
        "image/jpeg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/webp" => bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP",
        _ => false,
    }
}

fn image_size(content_type: &str, bytes: &[u8]) -> Option<(u32, u32)> {
    match content_type {
        "image/png" => png_size(bytes),
        "image/jpeg" => jpeg_size(bytes),
        "image/webp" => webp_size(bytes),
        _ => None,
    }
}

fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((width, height)).filter(|(width, height)| *width > 0 && *height > 0)
}

fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut index = 2usize;
    while index + 8 < bytes.len() && bytes[index] == 0xff {
        index += 1;
        let marker = *bytes.get(index)?;
        index += 1;
        if marker == 0xd8 || marker == 0xd9 {
            continue;
        }
        let length = u16::from_be_bytes([*bytes.get(index)?, *bytes.get(index + 1)?]) as usize;
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            let height = u16::from_be_bytes([*bytes.get(index + 3)?, *bytes.get(index + 4)?]);
            let width = u16::from_be_bytes([*bytes.get(index + 5)?, *bytes.get(index + 6)?]);
            return Some((u32::from(width), u32::from(height)))
                .filter(|(width, height)| *width > 0 && *height > 0);
        }
        index = index.checked_add(length)?;
    }
    None
}

fn webp_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 || &bytes[12..16] != b"VP8X" {
        return None;
    }
    let width =
        1 + u32::from(bytes[24]) + (u32::from(bytes[25]) << 8) + (u32::from(bytes[26]) << 16);
    let height =
        1 + u32::from(bytes[27]) + (u32::from(bytes[28]) << 8) + (u32::from(bytes[29]) << 16);
    Some((width, height)).filter(|(width, height)| *width > 0 && *height > 0)
}

pub(crate) fn check_moment_id(id: &str) -> Result<()> {
    ensure!(moment_id(id), codes::INVALID_MOMENT_REQUEST);
    Ok(())
}

#[cfg(test)]
mod id_tests {
    use super::{comment_id, decode_images, moment_id, PostMomentRequest};
    use crate::moments_types::{MomentImageInput, MomentVisibility};

    #[test]
    fn decimal_ids_and_stand_ins_are_both_accepted() {
        assert!(moment_id("m0123456789abcdef"));
        assert!(comment_id("c0123456789abcdef"));
        assert!(moment_id("1"));
        assert!(comment_id("18446744073709551615"));
        assert!(!moment_id("0"));
        assert!(!moment_id("01"));
        assert!(!moment_id("18446744073709551616"));
    }

    #[test]
    fn a_preview_reports_size_and_rejects_a_tenth_image() {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let image = MomentImageInput {
            content_type: "image/png".into(),
            data_base64: png.into(),
        };
        let request = PostMomentRequest {
            text: String::new(),
            images: vec![image.clone(), image.clone()],
            visibility: MomentVisibility::default(),
        };
        let preview = request.preview().unwrap();
        assert_eq!(preview.image_count, 2);
        assert_eq!(
            preview.visibility.mode,
            super::MomentVisibilityMode::Private
        );
        assert_eq!(preview.images[0].width, Some(1));
        assert_eq!(preview.images[0].height, Some(1));
        assert_eq!(preview.images[1].byte_length, preview.images[0].byte_length);
        assert!(preview.images[0].byte_length > 0);
        let too_many = PostMomentRequest {
            text: String::new(),
            images: vec![image; 10],
            visibility: MomentVisibility::default(),
        };
        assert!(too_many.preview().is_err());
        assert!(decode_images(&[]).unwrap().is_empty());
        assert!(!moment_id("m0123456789ABCDEF"));
    }
}
