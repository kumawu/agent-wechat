//! Account-owned Moments reads. A lost reply is a transport error and is not retried.
use super::*;

impl NativeClient {
    /// Read one page of this account's Moments timeline.
    ///
    /// `max_id` is zero for the newest page, or the oldest id already returned.
    /// A non-zero service code is [`crate::moments::MomentsRejected`].
    pub async fn read_moments_timeline(&self, max_id: u64) -> Result<crate::sns::SnsPage> {
        self.account_single_rpc(
            move |state| {
                Ok((
                    crate::sns::TIMELINE_CGI,
                    Cow::Borrowed(crate::sns::TIMELINE_PATH),
                    crate::sns::timeline_request(state, max_id)?,
                ))
            },
            |_, raw| crate::sns::decode_page(&raw),
        )
        .await
    }

    /// Read one page of `username`'s Moments posts.
    ///
    /// `max_id` is zero for the newest page. A non-zero service code is
    /// [`crate::moments::MomentsRejected`].
    pub async fn read_moments_user_page(
        &self,
        username: &str,
        max_id: u64,
    ) -> Result<crate::sns::SnsPage> {
        let username = username.to_owned();
        self.account_single_rpc(
            move |state| {
                Ok((
                    crate::sns::USER_PAGE_CGI,
                    Cow::Borrowed(crate::sns::USER_PAGE_PATH),
                    crate::sns::user_page_request(state, &username, max_id)?,
                ))
            },
            |_, raw| crate::sns::decode_page(&raw),
        )
        .await
    }

    /// Read one Moments post.
    ///
    /// A missing post is `moment_not_found`. A non-zero service code is
    /// [`crate::moments::MomentsRejected`].
    pub async fn read_moments_object(&self, id: u64) -> Result<crate::sns::SnsPost> {
        self.account_single_rpc(
            move |state| {
                Ok((
                    crate::sns::DETAIL_CGI,
                    Cow::Borrowed(crate::sns::DETAIL_PATH),
                    crate::sns::detail_request(state, id)?,
                ))
            },
            |_, raw| crate::sns::decode_detail(&raw),
        )
        .await
    }
}
