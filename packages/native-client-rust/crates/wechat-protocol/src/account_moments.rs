//! Account-owned Moments calls. A failure names the CGI and which layer stopped.
use super::*;

fn explained<T>(cgi: &'static str, cgi_id: u16, result: Result<T>) -> Result<T> {
    result.map_err(|error| {
        anyhow::Error::new(crate::moments::MomentsFailure::capture(cgi, cgi_id, &error))
    })
}

impl NativeClient {
    /// Read one page of this account's Moments timeline.
    ///
    /// `max_id` is zero for the newest page, or the oldest id already returned.
    /// A non-zero service code is [`crate::moments::MomentsRejected`].
    pub async fn read_moments_timeline(&self, max_id: u64) -> Result<crate::sns::SnsPage> {
        explained(
            "mmsnstimeline",
            crate::sns::TIMELINE_CGI,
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
            .await,
        )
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
        explained(
            "mmsnsuserpage",
            crate::sns::USER_PAGE_CGI,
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
            .await,
        )
    }

    /// Read one Moments post.
    ///
    /// A missing post is `moment_not_found`. A non-zero service code is
    /// [`crate::moments::MomentsRejected`].
    pub async fn read_moments_object(&self, id: u64) -> Result<crate::sns::SnsPost> {
        explained(
            "mmsnsobjectdetail",
            crate::sns::DETAIL_CGI,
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
            .await,
        )
    }

    /// Upload one Moments image and return its remote address.
    ///
    /// A non-zero service code is [`crate::moments::MomentsRejected`]. No address
    /// in an accepted reply is `moments_upload_failed`.
    pub async fn upload_moments_image(
        &self,
        bytes: &[u8],
        client_id: &str,
    ) -> Result<crate::sns::UploadedImage> {
        let bytes = bytes.to_vec();
        let client_id = client_id.to_owned();
        explained(
            "mmsnsupload",
            crate::sns_write::UPLOAD_CGI,
            self.account_single_rpc(
                move |state| {
                    Ok((
                        crate::sns_write::UPLOAD_CGI,
                        Cow::Borrowed(crate::sns_write::UPLOAD_PATH),
                        crate::sns_write::upload_request(state, &bytes, &client_id)?,
                    ))
                },
                |_, raw| crate::sns_write::decode_upload(&raw),
            )
            .await,
        )
    }

    /// Publish one Moments post from description XML.
    ///
    /// `private` is only-the-author. A non-zero service code is
    /// [`crate::moments::MomentsRejected`].
    pub async fn post_moments(
        &self,
        xml: &str,
        private: bool,
        client_id: &str,
    ) -> Result<crate::sns::SnsPost> {
        let xml = xml.to_owned();
        let client_id = client_id.to_owned();
        explained(
            "mmsnspost",
            crate::sns_write::POST_CGI,
            self.account_single_rpc(
                move |state| {
                    Ok((
                        crate::sns_write::POST_CGI,
                        Cow::Borrowed(crate::sns_write::POST_PATH),
                        crate::sns_write::post_request(state, &xml, private, &client_id)?,
                    ))
                },
                |_, raw| crate::sns_write::decode_post(&raw),
            )
            .await,
        )
    }

    /// Like a post, or add a text comment. `action` is 1 or 2.
    ///
    /// A non-zero service code is [`crate::moments::MomentsRejected`].
    pub async fn comment_on_moment(
        &self,
        id: u64,
        action: u64,
        text: &str,
        reply_id: u64,
        created_at: u32,
    ) -> Result<()> {
        let text = text.to_owned();
        explained(
            "mmsnscomment",
            crate::sns_write::COMMENT_CGI,
            self.account_single_rpc(
                move |state| {
                    Ok((
                        crate::sns_write::COMMENT_CGI,
                        Cow::Borrowed(crate::sns_write::COMMENT_PATH),
                        crate::sns_write::comment_request(
                            state, id, action, &text, reply_id, created_at,
                        )?,
                    ))
                },
                |_, raw| crate::sns_write::decode_ack(&raw),
            )
            .await,
        )
    }

    /// Apply one object operation, such as removing a like or deleting a post.
    ///
    /// A non-zero service code is [`crate::moments::MomentsRejected`].
    pub async fn operate_on_moment(&self, id: u64, op_type: u64) -> Result<()> {
        explained(
            "mmsnsobjectop",
            crate::sns_write::OBJECT_OP_CGI,
            self.account_single_rpc(
                move |state| {
                    Ok((
                        crate::sns_write::OBJECT_OP_CGI,
                        Cow::Borrowed(crate::sns_write::OBJECT_OP_PATH),
                        crate::sns_write::object_op_request(state, id, op_type)?,
                    ))
                },
                |_, raw| crate::sns_write::decode_ack(&raw),
            )
            .await,
        )
    }

    /// Read one Moments sync reply and return the business body without interpreting it.
    ///
    /// The key in the reply is not stored. A non-zero envelope is
    /// [`crate::moments::MomentsFailure`].
    pub async fn read_moments_sync(&self) -> Result<Vec<u8>> {
        explained(
            "mmsnssync",
            crate::sns_sync::CGI,
            self.account_single_rpc(
                |state| {
                    Ok((
                        crate::sns_sync::CGI,
                        Cow::Borrowed(crate::sns_sync::PATH),
                        crate::sns_sync::request(state)?,
                    ))
                },
                |_, raw| Ok(raw),
            )
            .await,
        )
    }

    /// Read one Moments reply and return the business body without interpreting it.
    ///
    /// `id` is the page cursor for a timeline or a user page, and the post id
    /// for a detail read. A user page requires `username`.
    pub async fn read_moments_reply(
        &self,
        kind: crate::sns::MomentsReadKind,
        username: Option<&str>,
        id: u64,
    ) -> Result<Vec<u8>> {
        let username = username.map(str::to_owned);
        let (name, cgi_id) = match kind {
            crate::sns::MomentsReadKind::Timeline => ("mmsnstimeline", crate::sns::TIMELINE_CGI),
            crate::sns::MomentsReadKind::UserPage => ("mmsnsuserpage", crate::sns::USER_PAGE_CGI),
            crate::sns::MomentsReadKind::Detail => ("mmsnsobjectdetail", crate::sns::DETAIL_CGI),
        };
        explained(
            name,
            cgi_id,
            self.account_single_rpc(
                move |state| {
                    let (cgi, path, body) = match kind {
                        crate::sns::MomentsReadKind::Timeline => (
                            crate::sns::TIMELINE_CGI,
                            crate::sns::TIMELINE_PATH,
                            crate::sns::timeline_request(state, id)?,
                        ),
                        crate::sns::MomentsReadKind::UserPage => {
                            let username = username.as_deref().unwrap_or("");
                            (
                                crate::sns::USER_PAGE_CGI,
                                crate::sns::USER_PAGE_PATH,
                                crate::sns::user_page_request(state, username, id)?,
                            )
                        }
                        crate::sns::MomentsReadKind::Detail => (
                            crate::sns::DETAIL_CGI,
                            crate::sns::DETAIL_PATH,
                            crate::sns::detail_request(state, id)?,
                        ),
                    };
                    Ok((cgi, Cow::Borrowed(path), body))
                },
                |_, raw| Ok(raw),
            )
            .await,
        )
    }
}
