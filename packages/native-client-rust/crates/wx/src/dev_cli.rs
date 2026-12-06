//! Hidden development commands.
use super::*;

#[derive(Subcommand)]
pub(crate) enum DevCommand {
    /// Read this account's Moments timeline once and print only a count.
    MomentsProbe,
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

pub(crate) async fn run(remote: &Remote, command: DevCommand) -> Result<Value> {
    match command {
        DevCommand::MomentsProbe => {
            remote
                .post(&remote.path("dev/moments-timeline-probe")?, json!({}))
                .await
        }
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
