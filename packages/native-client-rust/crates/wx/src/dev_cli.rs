//! Hidden development commands.
use super::*;

#[derive(Subcommand)]
pub(crate) enum DevCommand {
    /// Read one Channels route and print names and status codes only.
    #[command(name = "channels-live-probe")]
    ChannelsLiveProbe {
        /// `post-fields`, `live-object`, `live-info`, `live-stream`, `live-join`,
        /// `live-msg`, `live-like`, `live-comment`, or `live-square`.
        #[arg(long)]
        kind: String,
        /// Chat id of a stored Channels card.
        #[arg(long)]
        chat: Option<String>,
        /// Message id of a stored Channels card.
        #[arg(long)]
        message: Option<String>,
        /// Allow one live-join request.
        #[arg(long)]
        allow_join: bool,
        /// Allow one live-like or live-comment attempt.
        #[arg(long)]
        allow_write: bool,
        /// Comment text. At most 50 characters. It is not printed.
        #[arg(long)]
        text: Option<String>,
        /// Like count. Refused above 5.
        #[arg(long)]
        count: Option<u32>,
        /// Index into live ids cached by the last live-square in this daemon.
        #[arg(long)]
        from_square: Option<u32>,
    },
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
        DevCommand::ChannelsLiveProbe {
            kind,
            chat,
            message,
            allow_join,
            allow_write,
            text,
            count,
            from_square,
        } => {
            remote
                .post(
                    &remote.path("dev/channels-live-probe")?,
                    json!({
                        "kind": kind,
                        "chatId": chat,
                        "messageId": message,
                        "allowJoin": allow_join,
                        "allowWrite": allow_write,
                        "text": text,
                        "count": count,
                        "fromSquare": from_square,
                    }),
                )
                .await
        }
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
