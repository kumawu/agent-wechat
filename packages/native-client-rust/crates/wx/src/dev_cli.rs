//! Hidden development commands.
use super::*;

#[derive(Subcommand)]
pub(crate) enum DevCommand {
    /// Read this account's Moments timeline once and print only a count.
    MomentsProbe,
}

pub(crate) async fn run(remote: &Remote, command: DevCommand) -> Result<Value> {
    match command {
        DevCommand::MomentsProbe => {
            remote
                .post(&remote.path("dev/moments-timeline-probe")?, json!({}))
                .await
        }
    }
}
