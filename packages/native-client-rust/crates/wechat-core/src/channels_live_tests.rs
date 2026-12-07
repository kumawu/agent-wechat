use super::*;
use md5::Digest;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wechat_protocol::{AccountState, ChannelsLiveCall, ChannelsLiveReply};
use zeroize::Zeroizing;

struct Count(AtomicUsize);

impl crate::upstream::Upstream for Count {
    fn kind(&self) -> crate::upstream::UpstreamKind {
        crate::upstream::UpstreamKind::Simulator
    }

    fn channels_live_call(
        &self,
        _: &mut AccountState,
        _: ChannelsLiveCall,
    ) -> Result<ChannelsLiveReply> {
        self.0.fetch_add(1, Ordering::SeqCst);
        bail!("unexpected channels request")
    }
}

fn fixture() -> (tempfile::TempDir, Arc<Core>, Arc<Count>) {
    let (tmp, mut core) = crate::read_view::tests::fixture();
    let count = Arc::new(Count(AtomicUsize::new(0)));
    Arc::get_mut(&mut Arc::get_mut(&mut core).unwrap().shared)
        .unwrap()
        .upstream = count.clone();
    (tmp, core, count)
}

fn insert(tmp: &tempfile::TempDir, subtype: i64, xml: &str) -> (String, String) {
    let db = rusqlite::Connection::open(tmp.path().join("account/db_storage/message/message_0.db"))
        .unwrap();
    let password = [42u8; 32];
    assert_eq!(
        unsafe { rusqlite::ffi::sqlite3_key(db.handle(), password.as_ptr().cast(), 32) },
        0
    );
    db.execute_batch(
        "PRAGMA cipher_compatibility=4;PRAGMA cipher_page_size=4096;PRAGMA kdf_iter=256000;",
    )
    .unwrap();
    let _ = db.execute(
        "INSERT INTO Name2Id(rowid,user_name,is_session) VALUES(1,'room@chatroom',1),(2,'sender',0)",
        [],
    );
    let table = format!("Msg_{:x}", md5::Md5::digest(b"room@chatroom"));
    let _ = db.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS {table}(local_id INTEGER PRIMARY KEY,server_id INTEGER,local_type INTEGER,create_time INTEGER,real_sender_id INTEGER,message_content TEXT,source TEXT,WCDB_CT_message_content INTEGER,WCDB_CT_source INTEGER)"
    ));
    db.execute(
        &format!("INSERT INTO {table}(local_id,server_id,local_type,create_time,real_sender_id,message_content,source,WCDB_CT_message_content,WCDB_CT_source) VALUES(1,1,?1,1,2,?2,'',0,0)"),
        rusqlite::params![(subtype << 32) | 49, format!("sender:\n{xml}")],
    )
    .unwrap();
    let id = crate::message_id(&wechat_profile::SourceMessageId {
        database: "message/message_0.db".into(),
        table,
        local_id: "1".into(),
    })
    .unwrap();
    ("room@chatroom".into(), id)
}

fn live_xml() -> String {
    concat!(
        "<msg><appmsg><type>63</type><title>SENTINEL_TITLE</title><finderLive>",
        "<finderObjectId>42</finderObjectId>",
        "<objectNonceId>99_SENTINEL_NONCE</objectNonceId>",
        "<nickname>SENTINEL_NAME</nickname>",
        "<finderLiveID>SENTINEL_LIVE</finderLiveID>",
        "<finderUsername>SENTINEL_USER</finderUsername>",
        "<webUrl>https://SENTINEL_URL/live</webUrl>",
        "</finderLive></appmsg></msg>",
    )
    .into()
}

fn request(kind: &str, chat: &str, message: &str) -> ChannelsLiveProbeRequest {
    ChannelsLiveProbeRequest {
        kind: kind.into(),
        chat_id: Some(chat.into()),
        message_id: Some(message.into()),
        allow_join: false,
        allow_write: false,
        text: None,
        count: None,
        from_square: None,
    }
}

fn no_sentinel(text: &str) {
    assert!(!text.contains("SENTINEL_"), "{text}");
}

#[test]
fn subtype_63_lists_element_names_and_hides_values() {
    let (tmp, core, count) = fixture();
    let (chat, message) = insert(&tmp, 63, &live_xml());
    memory::testing_set_live_object(&core.ownership_generation, "one", "https://SENTINEL_URL/a");
    let report = core
        .channels_live_probe("one", request("live-stream", &chat, &message))
        .unwrap();
    let rendered = serde_json::to_string(&report).unwrap();
    assert_eq!(
        report.live_element_names.as_deref().unwrap(),
        [
            "finderObjectId",
            "objectNonceId",
            "nickname",
            "finderLiveID",
            "finderUsername",
            "webUrl",
        ]
    );
    assert!(report.flags.has_stream_url && report.flags.stream_https);
    assert_eq!(count.0.load(Ordering::SeqCst), 0);
    no_sentinel(&rendered);
}

#[test]
fn live_join_without_allow_join_sends_nothing() {
    let (tmp, core, count) = fixture();
    let (chat, message) = insert(&tmp, 63, &live_xml());
    let error = core
        .channels_live_probe("one", request("live-join", &chat, &message))
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        codes::CHANNELS_LIVE_JOIN_REFUSED.as_str()
    );
    assert_eq!(count.0.load(Ordering::SeqCst), 0);
    no_sentinel(&error.to_string());
}

#[test]
fn probes_wait_sixty_seconds() {
    let (tmp, core, count) = fixture();
    let (chat, message) = insert(&tmp, 63, &live_xml());
    memory::testing_mark_interval(&core.ownership_generation, "one");
    let error = core
        .channels_live_probe("one", request("post-fields", &chat, &message))
        .unwrap_err();
    assert_eq!(error.to_string(), codes::CHANNELS_LIVE_INTERVAL.as_str());
    assert_eq!(count.0.load(Ordering::SeqCst), 0);
    no_sentinel(&error.to_string());
}

#[test]
fn write_gates_refuse_before_a_request() {
    let (_tmp, core, count) = fixture();
    let generation = core.ownership_generation.clone();
    let base = ChannelsLiveProbeRequest {
        kind: "live-like".into(),
        chat_id: None,
        message_id: None,
        allow_join: false,
        allow_write: true,
        text: None,
        count: Some(1),
        from_square: None,
    };
    let refused = core
        .channels_live_probe(
            "one",
            ChannelsLiveProbeRequest {
                allow_write: false,
                ..base.clone()
            },
        )
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        codes::CHANNELS_LIVE_WRITE_REFUSED.as_str()
    );
    let over = core
        .channels_live_probe(
            "one",
            ChannelsLiveProbeRequest {
                count: Some(6),
                ..base.clone()
            },
        )
        .unwrap_err();
    assert_eq!(
        over.to_string(),
        codes::CHANNELS_LIVE_COUNT_REJECTED.as_str()
    );
    let long = "SENTINEL_COMMENT".repeat(4);
    let text_error = core
        .channels_live_probe(
            "one",
            ChannelsLiveProbeRequest {
                kind: "live-comment".into(),
                text: Some(long),
                ..base.clone()
            },
        )
        .unwrap_err();
    assert_eq!(
        text_error.to_string(),
        codes::CHANNELS_LIVE_TEXT_REJECTED.as_str()
    );
    no_sentinel(&text_error.to_string());
    let cookies = core.channels_live_probe("one", base.clone()).unwrap_err();
    assert_eq!(
        cookies.to_string(),
        codes::CHANNELS_LIVE_COOKIES_REQUIRED.as_str()
    );
    memory::testing_set_join_cookies(&generation, "one", "SENTINEL_COOKIES");
    memory::testing_fill_writes(&generation, "one");
    let cap = core.channels_live_probe("one", base.clone()).unwrap_err();
    assert_eq!(cap.to_string(), codes::CHANNELS_LIVE_WRITE_CAP.as_str());
    no_sentinel(&cap.to_string());
    assert_eq!(count.0.load(Ordering::SeqCst), 0);
}

#[test]
fn a_write_with_cookies_reports_missing_keys_and_hides_text() {
    let (_tmp, core, count) = fixture();
    memory::testing_set_join_cookies(&core.ownership_generation, "one", "SENTINEL_COOKIES");
    let error = core
        .channels_live_probe(
            "one",
            ChannelsLiveProbeRequest {
                kind: "live-comment".into(),
                chat_id: None,
                message_id: None,
                allow_join: false,
                allow_write: true,
                text: Some("SENTINEL_COMMENT".into()),
                count: None,
                from_square: None,
            },
        )
        .unwrap_err();
    let missing = error.downcast_ref::<ChannelsLiveKeysMissing>().unwrap();
    assert_eq!(missing.known, LIVE_COMMENT_KNOWN_KEYS);
    assert_eq!(missing.missing, LIVE_COMMENT_MISSING_KEYS);
    no_sentinel(&error.to_string());
    no_sentinel(&format!("{missing:?}"));
    let like = core
        .channels_live_probe(
            "one",
            ChannelsLiveProbeRequest {
                kind: "live-like".into(),
                chat_id: None,
                message_id: None,
                allow_join: false,
                allow_write: true,
                text: None,
                count: Some(5),
                from_square: None,
            },
        )
        .unwrap_err();
    assert_eq!(like.to_string(), codes::CHANNELS_LIVE_BAD_REQUEST.as_str());
    assert_eq!(count.0.load(Ordering::SeqCst), 0);
}

#[test]
fn square_rows_slide_for_five_minutes_and_stop_at_fifteen() {
    let (_tmp, core, _) = fixture();
    let generation = core.ownership_generation.clone();
    let account = "one";
    let born = Instant::now() - Duration::from_secs(10 * 60);
    let used = Instant::now() - Duration::from_secs(4 * 60);
    memory::testing_seed_span(&generation, account, born, used);
    assert_eq!(
        memory::testing_square_len(&generation, account, Instant::now()),
        1
    );
    assert!(memory::testing_ticket_cached(&generation, account));
    let idle = Instant::now() - Duration::from_secs(6 * 60);
    memory::testing_seed_span(&generation, account, Instant::now(), idle);
    assert_eq!(
        memory::testing_square_len(&generation, account, Instant::now()),
        0
    );
    assert!(memory::testing_ticket_cached(&generation, account));
    assert!(memory::testing_home_cached(&generation, account));
    let old = Instant::now() - Duration::from_secs(16 * 60);
    memory::testing_seed_span(&generation, account, old, Instant::now());
    assert_eq!(
        memory::testing_square_len(&generation, account, Instant::now()),
        0
    );
    assert!(memory::testing_ticket_cached(&generation, account));
}

#[test]
fn live_msg_without_cookies_does_not_send() {
    let (_tmp, core, count) = fixture();
    memory::testing_seed_span(
        &core.ownership_generation,
        "one",
        Instant::now(),
        Instant::now(),
    );
    let error = core
        .channels_live_probe(
            "one",
            ChannelsLiveProbeRequest {
                kind: "live-msg".into(),
                chat_id: None,
                message_id: None,
                allow_join: false,
                allow_write: false,
                text: None,
                count: None,
                from_square: Some(0),
            },
        )
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        codes::CHANNELS_LIVE_COOKIES_REQUIRED.as_str()
    );
    assert_eq!(count.0.load(Ordering::SeqCst), 0);
}

#[test]
fn live_stream_from_square_reports_scheme_and_qualities_only() {
    let (_tmp, core, count) = fixture();
    let generation = core.ownership_generation.clone();
    memory::testing_seed_span(&generation, "one", Instant::now(), Instant::now());
    let missing = core
        .channels_live_probe(
            "one",
            ChannelsLiveProbeRequest {
                kind: "live-stream".into(),
                chat_id: None,
                message_id: None,
                allow_join: false,
                allow_write: false,
                text: None,
                count: None,
                from_square: Some(0),
            },
        )
        .unwrap_err();
    let gap = missing.downcast_ref::<ChannelsLiveNotReady>().unwrap();
    assert_eq!(gap.fetched, "none");
    assert_eq!(gap.next, "live-info");
    memory::testing_set_stream(&generation, "one", "https", 2);
    let report = core
        .channels_live_probe(
            "one",
            ChannelsLiveProbeRequest {
                kind: "live-stream".into(),
                chat_id: None,
                message_id: None,
                allow_join: false,
                allow_write: false,
                text: None,
                count: None,
                from_square: Some(0),
            },
        )
        .unwrap();
    assert_eq!(report.stream_scheme.as_deref(), Some("https"));
    assert_eq!(report.stream_qualities, Some(2));
    assert_eq!(report.live_status, Some(1));
    assert!(report.base_ret.is_none());
    assert!(!format!("{report:?}").contains("://"));
    assert_eq!(count.0.load(Ordering::SeqCst), 0);
}

#[test]
fn join_without_init_names_live_init_and_sends_nothing() {
    let (_tmp, core, count) = fixture();
    memory::testing_seed_span(
        &core.ownership_generation,
        "one",
        Instant::now(),
        Instant::now(),
    );
    let error = core
        .channels_live_probe(
            "one",
            ChannelsLiveProbeRequest {
                kind: "live-join".into(),
                chat_id: None,
                message_id: None,
                allow_join: true,
                allow_write: false,
                text: None,
                count: None,
                from_square: Some(0),
            },
        )
        .unwrap_err();
    let gap = error.downcast_ref::<ChannelsLiveNotReady>().unwrap();
    assert_eq!(gap.fetched, "none");
    assert_eq!(gap.next, "live-init");
    assert_eq!(count.0.load(Ordering::SeqCst), 0);
}

#[test]
fn join_uses_the_cached_viewer_instead_of_the_anchor() {
    let (_tmp, core, _) = fixture();
    memory::testing_seed_span(
        &core.ownership_generation,
        "one",
        Instant::now(),
        Instant::now(),
    );
    let identity = memory::InitIdentity {
        userver_for_h5: Zeroizing::new("h5-token".into()),
        username: Zeroizing::new("viewer".into()),
        userver_is_number: false,
    };
    let plan = core
        .plan_from_square("one", Kind::LiveJoin, 0, None, Some(&identity))
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&plan.json).unwrap();
    assert_eq!(value["finder_username"], "viewer");
    assert_eq!(value["finder_basereq"]["userver_for_h5"], "h5-token");
    assert_eq!(value["scene"], 2);
    assert!(value.get("live_cookies").is_none());
}

#[test]
fn a_square_entry_reuses_the_home_page_until_that_transfer_is_rejected() {
    let (_tmp, core, _) = fixture();
    let generation = core.ownership_generation.clone();
    memory::testing_seed_span(&generation, "one", Instant::now(), Instant::now());
    let plan = core
        .plan_from_square("one", Kind::LiveObject, 0, None, None)
        .unwrap();
    assert!(matches!(plan.target, ChannelsPageTarget::Home));
    assert!(plan.used_home);
    memory::with_slot(&generation, "one", Instant::now(), |slot| {
        memory::reject_home(slot, 9);
        Ok(())
    })
    .unwrap();
    let again = core
        .plan_from_square("one", Kind::LiveObject, 0, None, None)
        .unwrap();
    assert!(matches!(again.target, ChannelsPageTarget::Post(_)));
    assert!(!again.used_home);
}

#[test]
fn an_expired_square_cache_drops_live_ids() {
    let (_tmp, core, count) = fixture();
    memory::testing_expire_secrets(&core.ownership_generation, "one");
    let error = core
        .channels_live_probe(
            "one",
            ChannelsLiveProbeRequest {
                kind: "live-info".into(),
                chat_id: None,
                message_id: None,
                allow_join: false,
                allow_write: false,
                text: None,
                count: None,
                from_square: Some(0),
            },
        )
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        codes::CHANNELS_LIVE_SQUARE_INDEX.as_str()
    );
    no_sentinel(&error.to_string());
    assert!(memory::testing_ticket_cached(
        &core.ownership_generation,
        "one"
    ));
    assert!(memory::testing_home_cached(
        &core.ownership_generation,
        "one"
    ));
    assert_eq!(count.0.load(Ordering::SeqCst), 0);
}
