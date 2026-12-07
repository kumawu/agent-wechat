//! Hidden development commands.
use super::*;

#[derive(Subcommand)]
pub(crate) enum DevCommand {
    /// Read one Channels route and print names and status codes only.
    #[command(name = "channels-live-probe")]
    ChannelsLiveProbe {
        /// `post-fields`, `live-object`, `live-info`, `live-stream`, `live-join`,
        /// `live-msg`, `live-like`, `live-comment`, `live-square`, or `live-init`.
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
    }
}
