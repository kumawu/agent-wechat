//! The local Moments stand-in: visibility, likes and replies, with no network.
use super::moments_memory::{MomentsWire, UnavailableMoments};
use super::moments_types::{MomentImageBytes, MomentVisibility};
use super::*;
use wechat_error::codes;
use wechat_protocol::{AccountState, DeviceProfile};

fn state(name: &str) -> AccountState {
    AccountState {
        schema: 1,
        device: DeviceProfile {
            device_id: vec![1; 16],
            device_type: "test".into(),
            client_version: -227271398,
        },
        uin: 1,
        own_username: name.into(),
        cookie: vec![1],
        session_key: vec![2; 16],
        request_key: vec![3; 16],
        response_key: vec![4; 16],
        auto_auth_key: vec![5],
        key_info: vec![6],
        database_password: Vec::new(),
        auth_snapshot: Default::default(),
        long_host: "simulation.invalid".into(),
        short_host: "simulation.invalid".into(),
    }
}

fn visibility(mode: MomentVisibilityMode, names: &[&str]) -> MomentVisibility {
    MomentVisibility {
        mode,
        usernames: names.iter().map(|name| (*name).to_owned()).collect(),
    }
}

#[test]
fn visibility_hides_private_posts_and_named_lists() {
    let moments = MemoryMoments::new();
    let mine = moments
        .post(
            &state("me"),
            "mine",
            &[],
            &visibility(MomentVisibilityMode::Private, &[]),
        )
        .unwrap();
    let shared = moments
        .post(
            &state("friend"),
            "shared",
            &[],
            &visibility(MomentVisibilityMode::ShareWith, &["me"]),
        )
        .unwrap();
    let hidden = moments
        .post(
            &state("friend"),
            "hidden",
            &[],
            &visibility(MomentVisibilityMode::Exclude, &["me"]),
        )
        .unwrap();
    let me = state("me");
    let page = moments
        .list(
            &me,
            &MomentQuery {
                username: None,
                cursor: None,
                limit: None,
            },
        )
        .unwrap();
    let ids: Vec<&str> = page.items.iter().map(|item| item.id.as_str()).collect();
    assert!(ids.contains(&mine.id.as_str()));
    assert!(ids.contains(&shared.id.as_str()));
    assert!(!ids.contains(&hidden.id.as_str()));
    assert!(moments.get(&me, &hidden.id).is_err());
}

#[test]
fn posted_image_bytes_stay_with_the_post() {
    let moments = MemoryMoments::new();
    let bytes = b"\x89PNG\r\n\x1a\nrest".to_vec();
    let created = moments
        .post(
            &state("me"),
            "",
            &[MomentImageBytes {
                content_type: "image/png".into(),
                bytes: bytes.clone(),
                sha256: "abc".into(),
            }],
            &MomentVisibility::default(),
        )
        .unwrap();
    assert_eq!(moments.image_len(&created.id, 0), Some(bytes.len()));
    assert!(created.id.starts_with('m') && created.images[0].id.starts_with('i'));
}

#[test]
fn a_reply_names_the_comment_it_answers() {
    let moments = MemoryMoments::new();
    let me = state("me");
    let created = moments
        .post(&me, "note", &[], &MomentVisibility::default())
        .unwrap();
    let commented = moments.comment(&me, &created.id, "first", None).unwrap();
    let reply = moments
        .comment(&me, &created.id, "second", Some(&commented.comments[0].id))
        .unwrap();
    assert_eq!(
        reply.comments[1].reply_to.as_deref(),
        Some(reply.comments[0].id.as_str())
    );
    let liked = moments.like(&me, &created.id).unwrap();
    let liked_again = moments.like(&me, &created.id).unwrap();
    assert_eq!(liked.likes.len(), 1);
    assert_eq!(liked_again.likes.len(), 1);
    assert!(moments.unlike(&me, &created.id).unwrap().likes.is_empty());
}

#[test]
fn the_author_can_delete_a_post() {
    let moments = MemoryMoments::new();
    let me = state("me");
    let created = moments
        .post(&me, "note", &[], &MomentVisibility::default())
        .unwrap();
    let deleted = moments.delete(&me, &created.id).unwrap();
    assert_eq!(deleted.id, created.id);
    assert!(moments.get(&me, &created.id).is_err());
    let other = moments
        .post(
            &state("friend"),
            "theirs",
            &[],
            &MomentVisibility::default(),
        )
        .unwrap();
    assert!(moments.delete(&me, &other.id).is_err());
}

#[test]
fn unavailable_moments_submit_nothing() {
    let error = UnavailableMoments
        .post(&state("me"), "text", &[], &MomentVisibility::default())
        .unwrap_err();
    assert!(codes::MOMENTS_PROTOCOL_UNAVAILABLE.is(&error));
}
