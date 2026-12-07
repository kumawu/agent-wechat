//! Account-owned read of the Moments timeline. One request, no write.
use super::*;

impl NativeClient {
    /// Read the first page of this account's Moments timeline.
    ///
    /// The result is only a service code and a count. A lost reply is reported
    /// as a transport error and is not retried here.
    pub async fn probe_moments_timeline(&self) -> Result<crate::moments_timeline::TimelinePage> {
        self.account_single_rpc(
            |state| {
                Ok((
                    crate::moments_timeline::CGI,
                    Cow::Borrowed(crate::moments_timeline::PATH),
                    crate::moments_timeline::request(state)?,
                ))
            },
            |_, raw| crate::moments_timeline::decode(&raw),
        )
        .await
    }
}
