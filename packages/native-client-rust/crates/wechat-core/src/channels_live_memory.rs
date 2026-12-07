//! In-memory Channels probe cache. Nothing here is written to disk.
use anyhow::{bail, Result};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use wechat_error::codes;
use wechat_protocol::{ChannelsLiveFlags, ChannelsPage, ChannelsPageTarget, ChannelsTicket};
use zeroize::Zeroizing;

const INTERVAL: Duration = Duration::from_secs(60);
const SECRET_TTL: Duration = Duration::from_secs(5 * 60);
pub(super) const WRITE_CAP: u32 = 3;

#[derive(Default)]
struct Memory {
    slots: BTreeMap<String, Slot>,
}

#[derive(Default)]
pub(super) struct Slot {
    secrets_at: Option<Instant>,
    ticket: Option<ChannelsTicket>,
    post_pages: BTreeMap<u64, ChannelsPage>,
    home_page: Option<ChannelsPage>,
    live_cookies: Option<Zeroizing<String>>,
    cookies_from_join: bool,
    flags: ChannelsLiveFlags,
    saw_live_object: bool,
    square: Vec<CachedLive>,
    last_request: Option<Instant>,
    write_day: i32,
    write_count: u32,
}

pub(super) struct CachedLive {
    pub live_id: Zeroizing<String>,
    pub object_id: Option<u64>,
    pub nonce: Zeroizing<String>,
    pub finder_username: Zeroizing<String>,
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
    let expired = slot
        .secrets_at
        .is_some_and(|start| now.saturating_duration_since(start) >= SECRET_TTL);
    if !expired {
        return;
    }
    slot.secrets_at = None;
    slot.ticket = None;
    slot.post_pages.clear();
    slot.home_page = None;
    slot.live_cookies = None;
    slot.cookies_from_join = false;
    slot.flags = ChannelsLiveFlags::default();
    slot.saw_live_object = false;
    slot.square.clear();
}

pub(super) fn touch(slot: &mut Slot, now: Instant) {
    if slot.secrets_at.is_none() {
        slot.secrets_at = Some(now);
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
    slot.ticket.as_ref()
}

pub(super) fn set_ticket(slot: &mut Slot, ticket: ChannelsTicket, now: Instant) {
    slot.ticket = Some(ticket);
    touch(slot, now);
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
    touch(slot, now);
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
    touch(slot, now);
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
        })
        .collect();
    touch(slot, now);
}

pub(super) fn square(slot: &Slot, index: u32) -> Result<&CachedLive> {
    slot.square
        .get(index as usize)
        .ok_or_else(|| anyhow::anyhow!(codes::CHANNELS_LIVE_SQUARE_INDEX))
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
    slot.secrets_at = Some(Instant::now());
}

#[cfg(test)]
pub(super) fn testing_set_live_object(generation: &str, account: &str, stream_url: &str) {
    let mut guard = memory().lock().unwrap();
    let slot = guard.slots.entry(key(generation, account)).or_default();
    slot.saw_live_object = true;
    slot.flags.has_stream_url = !stream_url.is_empty();
    slot.flags.stream_https = stream_url.starts_with("https://");
    slot.secrets_at = Some(Instant::now());
}

#[cfg(test)]
pub(super) fn testing_expire_secrets(generation: &str, account: &str) {
    let mut guard = memory().lock().unwrap();
    let slot = guard.slots.entry(key(generation, account)).or_default();
    slot.secrets_at = Some(Instant::now() - SECRET_TTL - Duration::from_secs(1));
    slot.square.push(CachedLive {
        live_id: Zeroizing::new("SENTINEL_LIVE".into()),
        object_id: Some(1),
        nonce: Zeroizing::new("1_SENTINEL".into()),
        finder_username: Zeroizing::new("SENTINEL_USER".into()),
    });
    slot.cookies_from_join = true;
    slot.live_cookies = Some(Zeroizing::new("SENTINEL_COOKIES".into()));
}
