//! In-memory Channels probe cache. Nothing here is written to disk.
use anyhow::{bail, Result};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use wechat_error::codes;
use wechat_protocol::{ChannelsLiveFlags, ChannelsPage, ChannelsPageTarget, ChannelsTicket};
use zeroize::Zeroizing;

const INTERVAL: Duration = Duration::from_secs(60);
/// Square rows, live ids and cookies expire after this long without a read.
const SECRET_IDLE: Duration = Duration::from_secs(5 * 60);
/// Those same values also expire this long after they were first stored.
const SECRET_HARD: Duration = Duration::from_secs(15 * 60);
pub(super) const WRITE_CAP: u32 = 3;

struct SecretSpan {
    born: Instant,
    used: Instant,
}

struct HeldTicket {
    ticket: ChannelsTicket,
    /// `None` when the server did not give a lifetime. It is not invented.
    expires_at: Option<Instant>,
}

#[derive(Default)]
struct Memory {
    slots: BTreeMap<String, Slot>,
}

#[derive(Default)]
pub(super) struct Slot {
    secrets: Option<SecretSpan>,
    ticket: Option<HeldTicket>,
    post_pages: BTreeMap<u64, ChannelsPage>,
    home_page: Option<ChannelsPage>,
    /// Object ids whose home-page transfer was rejected. The next probe uses the post page.
    home_rejected: BTreeMap<u64, ()>,
    live_cookies: Option<Zeroizing<String>>,
    userver_for_h5: Option<Zeroizing<String>>,
    userver_is_number: bool,
    viewer_username: Option<Zeroizing<String>>,
    cookies_from_join: bool,
    flags: ChannelsLiveFlags,
    saw_live_object: bool,
    square: Vec<CachedLive>,
    last_request: Option<Instant>,
    write_day: i32,
    write_count: u32,
}

#[derive(Clone)]
pub(super) struct CachedLive {
    pub live_id: Zeroizing<String>,
    pub object_id: Option<u64>,
    pub nonce: Zeroizing<String>,
    pub finder_username: Zeroizing<String>,
    pub live_status: Option<i64>,
    pub stream_scheme: Option<String>,
    pub stream_qualities: Option<u32>,
}

fn memory() -> &'static Mutex<Memory> {
    static MEMORY: OnceLock<Mutex<Memory>> = OnceLock::new();
    MEMORY.get_or_init(|| Mutex::new(Memory::default()))
}

fn key(generation: &str, account: &str) -> String {
    format!("{generation}\n{account}")
}

pub(super) fn with_slot<T>(
    generation: &str,
    account: &str,
    now: Instant,
    body: impl FnOnce(&mut Slot) -> Result<T>,
) -> Result<T> {
    let mut guard = memory()
        .lock()
        .map_err(|_| anyhow::anyhow!("channels live cache unavailable"))?;
    let slot = guard.slots.entry(key(generation, account)).or_default();
    expire(slot, now);
    body(slot)
}

fn expire(slot: &mut Slot, now: Instant) {
    if slot
        .ticket
        .as_ref()
        .is_some_and(|held| held.expires_at.is_some_and(|at| now >= at))
    {
        slot.ticket = None;
    }
    let Some(span) = slot.secrets.as_ref() else {
        return;
    };
    let idle = now.saturating_duration_since(span.used) >= SECRET_IDLE;
    let hard = now.saturating_duration_since(span.born) >= SECRET_HARD;
    if !idle && !hard {
        return;
    }
    slot.secrets = None;
    slot.live_cookies = None;
    slot.userver_for_h5 = None;
    slot.userver_is_number = false;
    slot.viewer_username = None;
    slot.cookies_from_join = false;
    slot.flags = ChannelsLiveFlags::default();
    slot.saw_live_object = false;
    slot.square.clear();
    slot.home_rejected.clear();
}

/// Slide the idle window. The hard cap stays at the first insert.
pub(super) fn note_use(slot: &mut Slot, now: Instant) {
    match slot.secrets.as_mut() {
        Some(span) => span.used = now,
        None => {
            slot.secrets = Some(SecretSpan {
                born: now,
                used: now,
            })
        }
    }
}

pub(super) fn admit(slot: &Slot, now: Instant) -> Result<()> {
    if slot
        .last_request
        .is_some_and(|start| now.saturating_duration_since(start) < INTERVAL)
    {
        bail!(codes::CHANNELS_LIVE_INTERVAL);
    }
    Ok(())
}

pub(super) fn mark_request(slot: &mut Slot, now: Instant) {
    slot.last_request = Some(now);
}

pub(super) fn has_join_cookies(slot: &Slot) -> bool {
    slot.cookies_from_join
        && slot
            .live_cookies
            .as_ref()
            .is_some_and(|value| !value.is_empty())
}

pub(super) fn cookies(slot: &Slot) -> &str {
    slot.live_cookies
        .as_ref()
        .map(|value| value.as_str())
        .unwrap_or("")
}

pub(super) fn writes_used(slot: &Slot, day: i32) -> u32 {
    if slot.write_day == day {
        slot.write_count
    } else {
        0
    }
}

pub(super) fn ticket(slot: &Slot) -> Option<&ChannelsTicket> {
    slot.ticket.as_ref().map(|held| &held.ticket)
}

pub(super) fn set_ticket(slot: &mut Slot, ticket: ChannelsTicket, now: Instant) {
    let expires_at = ticket
        .lifetime_seconds
        .map(|seconds| now + Duration::from_secs(seconds));
    slot.ticket = Some(HeldTicket { ticket, expires_at });
}

pub(super) fn page<'a>(slot: &'a Slot, target: &ChannelsPageTarget) -> Option<&'a ChannelsPage> {
    match target {
        ChannelsPageTarget::Home => slot.home_page.as_ref(),
        ChannelsPageTarget::Post(post) => slot.post_pages.get(&post.object_id),
    }
}

pub(super) fn set_page(
    slot: &mut Slot,
    target: &ChannelsPageTarget,
    page: ChannelsPage,
    now: Instant,
) {
    match target {
        ChannelsPageTarget::Home => slot.home_page = Some(page),
        ChannelsPageTarget::Post(post) => {
            slot.post_pages.insert(post.object_id, page);
        }
    }
    let _ = now;
}

pub(super) fn store_material(
    slot: &mut Slot,
    material: &wechat_protocol::ChannelsLiveMaterial,
    from_join: bool,
    live_object: bool,
    now: Instant,
) {
    if !material.live_cookies().is_empty() {
        slot.live_cookies = Some(Zeroizing::new(material.live_cookies().to_owned()));
        if from_join {
            slot.cookies_from_join = true;
        }
    }
    if live_object {
        slot.flags = material.flags();
        slot.saw_live_object = true;
    }
    if !material.live_cookies().is_empty() || live_object {
        note_use(slot, now);
    }
}

pub(super) fn saw_live_object(slot: &Slot) -> bool {
    slot.saw_live_object
}

pub(super) fn flags(slot: &Slot) -> ChannelsLiveFlags {
    slot.flags
}

pub(super) fn store_square(
    slot: &mut Slot,
    hits: &[wechat_protocol::ChannelsSquareHit],
    now: Instant,
) {
    slot.square = hits
        .iter()
        .map(|hit| CachedLive {
            live_id: Zeroizing::new(hit.live_id().to_owned()),
            object_id: hit.object_id(),
            nonce: Zeroizing::new(hit.nonce().to_owned()),
            finder_username: Zeroizing::new(hit.finder_username().to_owned()),
            live_status: hit.live_status(),
            stream_scheme: None,
            stream_qualities: None,
        })
        .collect();
    note_use(slot, now);
}

pub(super) fn square(slot: &mut Slot, index: u32, now: Instant) -> Result<&CachedLive> {
    if index as usize >= slot.square.len() {
        bail!(codes::CHANNELS_LIVE_SQUARE_INDEX);
    }
    if let Some(span) = slot.secrets.as_mut() {
        span.used = now;
    }
    Ok(&slot.square[index as usize])
}

pub(super) fn home_was_rejected(slot: &Slot, object_id: u64) -> bool {
    slot.home_rejected.contains_key(&object_id)
}

pub(super) fn reject_home(slot: &mut Slot, object_id: u64) {
    slot.home_rejected.insert(object_id, ());
}

pub(super) fn note_stream(
    slot: &mut Slot,
    object_id: Option<u64>,
    scheme: Option<&str>,
    qualities: Option<u32>,
    status: Option<i64>,
    now: Instant,
) {
    let Some(object_id) = object_id else {
        return;
    };
    let Some(index) = slot
        .square
        .iter()
        .position(|hit| hit.object_id == Some(object_id))
    else {
        return;
    };
    {
        let hit = &mut slot.square[index];
        if let Some(scheme) = scheme {
            hit.stream_scheme = Some(scheme.to_owned());
        }
        if let Some(qualities) = qualities {
            hit.stream_qualities = Some(qualities);
        }
        if let Some(status) = status {
            hit.live_status = Some(status);
        }
    }
    if let Some(span) = slot.secrets.as_mut() {
        span.used = now;
    }
}

pub(super) struct InitIdentity {
    pub userver_for_h5: Zeroizing<String>,
    pub username: Zeroizing<String>,
    pub userver_is_number: bool,
}

pub(super) fn store_init(
    slot: &mut Slot,
    userver: &str,
    username: &str,
    userver_is_number: bool,
    now: Instant,
) {
    if userver.is_empty() || username.is_empty() {
        return;
    }
    slot.userver_for_h5 = Some(Zeroizing::new(userver.to_owned()));
    slot.userver_is_number = userver_is_number;
    slot.viewer_username = Some(Zeroizing::new(username.to_owned()));
    note_use(slot, now);
}

pub(super) fn read_init(slot: &mut Slot, now: Instant) -> Option<InitIdentity> {
    let userver = slot.userver_for_h5.as_ref()?.clone();
    let username = slot.viewer_username.as_ref()?.clone();
    if userver.is_empty() || username.is_empty() {
        return None;
    }
    if let Some(span) = slot.secrets.as_mut() {
        span.used = now;
    }
    Some(InitIdentity {
        userver_for_h5: userver,
        username,
        userver_is_number: slot.userver_is_number,
    })
}

pub(super) fn record_write(slot: &mut Slot, day: i32) {
    if slot.write_day != day {
        slot.write_day = day;
        slot.write_count = 0;
    }
    slot.write_count = slot.write_count.saturating_add(1);
}

pub(super) fn today() -> i32 {
    use chrono::Datelike;
    let date = chrono::Utc::now().date_naive();
    date.year() * 1000 + i32::try_from(date.ordinal()).unwrap_or(0)
}

#[cfg(test)]
pub(super) fn testing_mark_interval(generation: &str, account: &str) {
    let mut guard = memory().lock().unwrap();
    let slot = guard.slots.entry(key(generation, account)).or_default();
    slot.last_request = Some(Instant::now());
}

#[cfg(test)]
pub(super) fn testing_fill_writes(generation: &str, account: &str) {
    let mut guard = memory().lock().unwrap();
    let slot = guard.slots.entry(key(generation, account)).or_default();
    slot.write_day = today();
    slot.write_count = WRITE_CAP;
}

#[cfg(test)]
pub(super) fn testing_set_join_cookies(generation: &str, account: &str, cookies: &str) {
    let mut guard = memory().lock().unwrap();
    let slot = guard.slots.entry(key(generation, account)).or_default();
    slot.live_cookies = Some(Zeroizing::new(cookies.to_owned()));
    slot.cookies_from_join = true;
    note_use(slot, Instant::now());
}

#[cfg(test)]
pub(super) fn testing_set_live_object(generation: &str, account: &str, stream_url: &str) {
    let mut guard = memory().lock().unwrap();
    let slot = guard.slots.entry(key(generation, account)).or_default();
    slot.saw_live_object = true;
    slot.flags.has_stream_url = !stream_url.is_empty();
    slot.flags.stream_https = stream_url.starts_with("https://");
    note_use(slot, Instant::now());
}

#[cfg(test)]
pub(super) fn testing_expire_secrets(generation: &str, account: &str) {
    let mut guard = memory().lock().unwrap();
    let slot = guard.slots.entry(key(generation, account)).or_default();
    let stale = Instant::now() - SECRET_IDLE - Duration::from_secs(1);
    slot.secrets = Some(SecretSpan {
        born: stale,
        used: stale,
    });
    slot.square.push(CachedLive {
        live_id: Zeroizing::new("SENTINEL_LIVE".into()),
        object_id: Some(1),
        nonce: Zeroizing::new("1_SENTINEL".into()),
        finder_username: Zeroizing::new("SENTINEL_USER".into()),
        live_status: None,
        stream_scheme: None,
        stream_qualities: None,
    });
    slot.cookies_from_join = true;
    slot.live_cookies = Some(Zeroizing::new("SENTINEL_COOKIES".into()));
    slot.ticket = Some(HeldTicket {
        ticket: ChannelsTicket::for_tests(b"ticket"),
        expires_at: Some(Instant::now() + Duration::from_secs(3600)),
    });
    slot.home_page = Some(ChannelsPage::for_tests(b"home-page"));
}

#[cfg(test)]
pub(super) fn testing_ticket_cached(generation: &str, account: &str) -> bool {
    let now = Instant::now();
    with_slot(generation, account, now, |slot| Ok(ticket(slot).is_some())).unwrap_or(false)
}

#[cfg(test)]
pub(super) fn testing_home_cached(generation: &str, account: &str) -> bool {
    let now = Instant::now();
    with_slot(generation, account, now, |slot| {
        Ok(page(slot, &ChannelsPageTarget::Home).is_some())
    })
    .unwrap_or(false)
}

#[cfg(test)]
pub(super) fn testing_seed_span(generation: &str, account: &str, born: Instant, used: Instant) {
    let mut guard = memory().lock().unwrap();
    let slot = guard.slots.entry(key(generation, account)).or_default();
    slot.secrets = Some(SecretSpan { born, used });
    slot.square.push(CachedLive {
        live_id: Zeroizing::new("9".into()),
        object_id: Some(9),
        nonce: Zeroizing::new("8_x".into()),
        finder_username: Zeroizing::new("anchor".into()),
        live_status: Some(1),
        stream_scheme: None,
        stream_qualities: None,
    });
    slot.ticket = Some(HeldTicket {
        ticket: ChannelsTicket::for_tests(b"ticket"),
        expires_at: Some(born + Duration::from_secs(7200)),
    });
    slot.home_page = Some(ChannelsPage::for_tests(b"home-page"));
}

#[cfg(test)]
pub(super) fn testing_set_stream(generation: &str, account: &str, scheme: &str, qualities: u32) {
    let mut guard = memory().lock().unwrap();
    let slot = guard.slots.entry(key(generation, account)).or_default();
    if let Some(hit) = slot.square.first_mut() {
        hit.stream_scheme = Some(scheme.to_owned());
        hit.stream_qualities = Some(qualities);
    }
}

#[cfg(test)]
pub(super) fn testing_square_len(generation: &str, account: &str, now: Instant) -> usize {
    with_slot(generation, account, now, |slot| Ok(slot.square.len())).unwrap_or(0)
}
