//! `wx moments`: read and publish Moments posts, and like or comment on one.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use clap::ValueEnum;
use reqwest::Method;
use std::io::Read;
use wechat_core::{
    MomentCommentRequest, MomentImageInput, MomentVisibility, MomentVisibilityMode,
    PostMomentRequest,
};

#[derive(Subcommand)]
pub(crate) enum MomentsCommand {
    /// List the Moments timeline, or one person's posts.
    List {
        /// List this person's posts instead of the timeline.
        #[arg(long)]
        user: Option<String>,
        /// Continue from the next-page cursor of the previous result.
        #[arg(long)]
        cursor: Option<String>,
        /// Return at most this many posts, from 1 to 50.
        #[arg(long)]
        limit: Option<u32>,
    },
    /// Read one Moments post.
    Get {
        /// Post id from a list or an earlier write.
        id: String,
    },
    /// Publish a Moments post. Provide text, images, or both.
    Post {
        /// Post text. Required when no image is given.
        #[arg(long)]
        text: Option<String>,
        /// Image to attach. Repeat for up to 9 JPEG, PNG or WebP files, 1 MiB each.
        #[arg(long = "image")]
        images: Vec<PathBuf>,
        /// Who can see the post. Defaults to only this account.
        #[arg(long, value_enum, default_value_t = VisibilityFlag::Private)]
        visibility: VisibilityFlag,
        /// Report image count, pixel size and byte size. Do not upload or publish.
        #[arg(long)]
        dry_run: bool,
        /// Username for share-with or exclude. Repeat to name more than one.
        #[arg(long = "user")]
        users: Vec<String>,
        /// Key that makes a retry return the original post instead of publishing again.
        #[arg(long, required_unless_present = "dry_run")]
        idempotency_key: Option<String>,
    },
    /// Like a Moments post.
    Like {
        /// Post id.
        id: String,
        /// Key that makes a retry return the original like instead of liking again.
        #[arg(long)]
        idempotency_key: String,
    },
    /// Remove this account's like from a Moments post.
    Unlike {
        /// Post id.
        id: String,
        /// Key that makes a retry return the original unlike.
        #[arg(long)]
        idempotency_key: String,
    },
    /// Delete one of this account's Moments posts.
    Delete {
        /// Post id.
        id: String,
        /// Key that makes a retry return the original deletion.
        #[arg(long)]
        idempotency_key: String,
    },
    /// Comment on a Moments post, or reply to one of its comments.
    Comment {
        /// Post id.
        id: String,
        /// Comment text.
        #[arg(long)]
        text: String,
        /// Comment id to reply to.
        #[arg(long)]
        reply_to: Option<String>,
        /// Key that makes a retry return the original comment.
        #[arg(long)]
        idempotency_key: String,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum VisibilityFlag {
    /// Visible to friends.
    Friends,
    /// Visible only to this account.
    Private,
    /// Visible only to the named users.
    #[value(name = "share-with")]
    ShareWith,
    /// Hidden from the named users.
    Exclude,
}

impl std::fmt::Display for VisibilityFlag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Friends => "friends",
            Self::Private => "private",
            Self::ShareWith => "share-with",
            Self::Exclude => "exclude",
        })
    }
}

pub(crate) async fn run(remote: &Remote, command: MomentsCommand) -> Result<Value> {
    match command {
        MomentsCommand::List {
            user,
            cursor,
            limit,
        } => {
            remote
                .get(&query(
                    remote.path("moments")?,
                    &[
                        ("username", user),
                        ("cursor", cursor),
                        ("limit", limit.map(|value| value.to_string())),
                    ],
                ))
                .await
        }
        MomentsCommand::Get { id } => {
            remote
                .get(&remote.path(&format!("moments/{}", encode(&id)))?)
                .await
        }
        MomentsCommand::Post {
            text,
            images,
            visibility,
            users,
            dry_run,
            idempotency_key,
        } => {
            let request = post_request(text, &images, visibility, users)?;
            if dry_run {
                return Ok(serde_json::to_value(request.preview()?)?);
            }
            let key = idempotency_key.context("an idempotency key is required")?;
            remote
                .request(
                    Method::POST,
                    &remote.path("moments")?,
                    Some(serde_json::to_value(request)?),
                    Some(&key),
                )
                .await
        }
        MomentsCommand::Like {
            id,
            idempotency_key,
        } => {
            write(
                remote,
                Method::POST,
                &format!("moments/{}/likes", encode(&id)),
                None,
                &idempotency_key,
            )
            .await
        }
        MomentsCommand::Unlike {
            id,
            idempotency_key,
        } => {
            write(
                remote,
                Method::DELETE,
                &format!("moments/{}/likes", encode(&id)),
                None,
                &idempotency_key,
            )
            .await
        }
        MomentsCommand::Delete {
            id,
            idempotency_key,
        } => {
            write(
                remote,
                Method::DELETE,
                &format!("moments/{}", encode(&id)),
                None,
                &idempotency_key,
            )
            .await
        }
        MomentsCommand::Comment {
            id,
            text,
            reply_to,
            idempotency_key,
        } => {
            let body = MomentCommentRequest { text, reply_to };
            write(
                remote,
                Method::POST,
                &format!("moments/{}/comments", encode(&id)),
                Some(serde_json::to_value(body)?),
                &idempotency_key,
            )
            .await
        }
    }
}

async fn write(
    remote: &Remote,
    method: Method,
    suffix: &str,
    body: Option<Value>,
    key: &str,
) -> Result<Value> {
    remote
        .request(method, &remote.path(suffix)?, body, Some(key))
        .await
}

pub(crate) fn post_body(
    text: Option<String>,
    images: &[PathBuf],
    visibility: VisibilityFlag,
    users: Vec<String>,
) -> Result<PostMomentRequest> {
    post_request(text, images, visibility, users)
}

fn post_request(
    text: Option<String>,
    images: &[PathBuf],
    visibility: VisibilityFlag,
    users: Vec<String>,
) -> Result<PostMomentRequest> {
    Ok(PostMomentRequest {
        text: text.unwrap_or_default(),
        images: read_images(images)?,
        visibility: MomentVisibility {
            mode: match visibility {
                VisibilityFlag::Friends => MomentVisibilityMode::Friends,
                VisibilityFlag::Private => MomentVisibilityMode::Private,
                VisibilityFlag::ShareWith => MomentVisibilityMode::ShareWith,
                VisibilityFlag::Exclude => MomentVisibilityMode::Exclude,
            },
            usernames: users,
        },
    })
}

fn read_images(paths: &[PathBuf]) -> Result<Vec<MomentImageInput>> {
    paths
        .iter()
        .map(|path| {
            let bytes = read_limited(path, 1024 * 1024)?;
            let content_type = image_type(&bytes).context("image must be JPEG, PNG or WebP")?;
            Ok(MomentImageInput {
                content_type: content_type.into(),
                data_base64: STANDARD.encode(bytes),
            })
        })
        .collect()
}

fn read_limited(path: &Path, max: usize) -> Result<Vec<u8>> {
    let file =
        std::fs::File::open(path).with_context(|| format!("cannot read {}", path.display()))?;
    let mut taken = file.take(max as u64 + 1);
    let mut bytes = Vec::new();
    taken.read_to_end(&mut bytes)?;
    if bytes.len() > max {
        bail!("{} is larger than 1 MiB", path.display());
    }
    Ok(bytes)
}

fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}
