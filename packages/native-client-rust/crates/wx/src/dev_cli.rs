//! Hidden development commands.
use super::*;

#[derive(Subcommand)]
pub(crate) enum DevCommand {
    /// Read this account's Moments timeline once and print only a count.
    MomentsProbe,
    /// Print a Moments sync request locally. No network and no account fields.
    #[command(name = "moments-sync-preview")]
    SyncPreview,
    /// Read Moments sync once. Lengths only. Requires the probe switch.
    #[command(name = "moments-sync-probe")]
    SyncProbe,
    /// Print a post body locally. No network, no post text, and no account fields.
    #[command(name = "moments-post-preview")]
    PostPreview {
        /// Post text. It is encoded and then omitted from the output.
        #[arg(long)]
        text: String,
        /// `private` or `friends`.
        #[arg(long, default_value = "private")]
        visibility: String,
    },
    /// Print field numbers and lengths for one Moments read. No text, name or address.
    MomentsShape {
        /// Read this person's posts. The name is sent and is not printed.
        #[arg(long)]
        user: Option<String>,
        /// Post id to read.
        #[arg(long)]
        post: Option<String>,
        /// Page cursor. Use the id printed by a previous timeline read.
        #[arg(long)]
        cursor: Option<String>,
    },
}

/// Build one post body and describe it. This does not open a connection.
pub(crate) fn preview_post(text: &str, visibility: &str) -> Result<Value> {
    let private = match visibility {
        "private" => true,
        "friends" => false,
        _ => bail!("visibility must be private or friends"),
    };
    wechat_protocol::sns::preview_post(text, private)
}

pub(crate) async fn run(remote: &Remote, command: DevCommand) -> Result<Value> {
    match command {
        DevCommand::MomentsProbe => {
            remote
                .post(&remote.path("dev/moments-timeline-probe")?, json!({}))
                .await
        }
        DevCommand::SyncPreview => wechat_protocol::sns::preview_sync(),
        DevCommand::SyncProbe => {
            remote
                .post(&remote.path("dev/moments-sync-probe")?, json!({}))
                .await
        }
        DevCommand::PostPreview { text, visibility } => preview_post(&text, &visibility),
        DevCommand::MomentsShape { user, post, cursor } => {
            let kind = if post.is_some() {
                "detail"
            } else if user.is_some() {
                "user"
            } else {
                "timeline"
            };
            remote
                .post(
                    &remote.path("dev/moments-shape")?,
                    json!({ "kind": kind, "username": user, "id": post, "cursor": cursor }),
                )
                .await
        }
    }
}
