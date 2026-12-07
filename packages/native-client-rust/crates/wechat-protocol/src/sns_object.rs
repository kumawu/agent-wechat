//! One post inside a Moments reply.
//!
//! Field 1 is the post id. The description is field 5, as XML or as a
//! length-prefixed buffer of that XML. Names and text stay in the returned
//! value and are not written to a log here.

use crate::protobuf as p;
use anyhow::{bail, Result};

const MAX_TEXT: usize = 64 * 1024;
const MAX_URL: usize = 2048;
const MAX_NAME: usize = 256;
const MAX_IMAGES: usize = 9;

/// A post returned by a Moments read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnsPost {
    /// Post id.
    pub id: u64,
    /// Author username.
    pub username: String,
    /// Unix seconds. Zero when the reply did not include a time.
    pub created_at: u32,
    /// Post text. Empty when the description had none.
    pub text: String,
    /// True when the description says only the author can see the post.
    pub private: bool,
    /// Image references, in listed order.
    pub images: Vec<SnsImage>,
    /// Likes, in listed order.
    pub likes: Vec<SnsLike>,
    /// Comments, in listed order.
    pub comments: Vec<SnsComment>,
}

/// An image reference. The bytes are not part of the reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnsImage {
    /// Image id within the post. A counter when the description omitted one.
    pub id: String,
    /// `image/jpeg`, `image/png` or `image/webp`.
    pub content_type: String,
    /// Remote image address.
    pub url: String,
    /// Smaller preview address. Empty when the description omitted one.
    pub thumb_url: String,
}

/// One like.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnsLike {
    /// Username of the account that liked the post.
    pub username: String,
    /// Unix seconds. Zero when the reply omitted a time.
    pub created_at: u32,
}

/// One comment or reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnsComment {
    /// Comment id.
    pub id: u64,
    /// Username of the account that wrote the comment.
    pub username: String,
    /// Comment text. Empty when the reply omitted it.
    pub text: String,
    /// Comment id this one replies to. Absent when it is not a reply.
    pub reply_to: Option<u64>,
    /// Unix seconds. Zero when the reply omitted a time.
    pub created_at: u32,
}

pub(crate) fn posts(fields: &[p::Field], number: u32) -> Result<Vec<SnsPost>> {
    let mut out = Vec::new();
    for field in fields.iter().filter(|field| field.number == number) {
        let p::Value::Bytes(body) = &field.value else {
            bail!("Invalid moments post");
        };
        if let Some(post) = one(body)? {
            out.push(post);
        }
        if out.len() == 64 {
            break;
        }
    }
    Ok(out)
}

fn one(body: &[u8]) -> Result<Option<SnsPost>> {
    let fields = p::decode(body)?;
    let id = match p::optional(&fields, 1)? {
        Some(p::Value::Varint(id)) if *id != 0 => *id,
        Some(p::Value::Varint(_)) | None => return Ok(None),
        Some(_) => bail!("Invalid moments post id"),
    };
    let described = description(&fields)?;
    let username = name_of(&text_field(&fields, 2)?, &described.username);
    let Some(username) = username else {
        return Ok(None);
    };
    let created_at = created(&fields, described.created_at)?;
    Ok(Some(SnsPost {
        id,
        username,
        created_at,
        text: described.text,
        private: described.private,
        images: described.images,
        likes: likes(&fields)?,
        comments: reactions(&fields, 12, true)?,
    }))
}

fn created(fields: &[p::Field], from_xml: u32) -> Result<u32> {
    let raw = match p::optional(fields, 4)? {
        Some(p::Value::Varint(value)) => *value,
        None => 0,
        Some(_) => bail!("Invalid moments time"),
    };
    if raw == 0 {
        return Ok(from_xml);
    }
    Ok(u32::try_from(raw).unwrap_or(from_xml))
}

fn description(fields: &[p::Field]) -> Result<Described> {
    let Some(bytes) = p::optional_data(fields, 5)? else {
        return Ok(Described::default());
    };
    if let Some(xml) = xml_text(bytes) {
        return Ok(read_xml(&xml));
    }
    if let Ok(inner) = p::unbuffer(bytes) {
        if let Some(xml) = xml_text(&inner) {
            return Ok(read_xml(&xml));
        }
    }
    Ok(Described::default())
}

fn xml_text(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    text.trim_start().starts_with('<').then(|| text.to_owned())
}

#[derive(Default)]
struct Described {
    username: String,
    created_at: u32,
    text: String,
    private: bool,
    images: Vec<SnsImage>,
}

fn read_xml(xml: &str) -> Described {
    let Ok(document) = roxmltree::Document::parse(xml) else {
        return Described::default();
    };
    let root = document.root_element();
    let root = if root.tag_name().name() == "TimelineObject" {
        root
    } else {
        match root
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "TimelineObject")
        {
            Some(found) => found,
            None => return Described::default(),
        }
    };
    Described {
        username: clipped(&child_text(root, "username"), MAX_NAME),
        created_at: child_text(root, "createTime").parse().unwrap_or(0),
        text: clipped(&child_text(root, "contentDesc"), MAX_TEXT),
        private: child_text(root, "private") == "1",
        images: images(root),
    }
}

fn child_text(node: roxmltree::Node<'_, '_>, name: &str) -> String {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
        .map(|child| child.text().unwrap_or("").trim().to_owned())
        .unwrap_or_default()
}

fn images(root: roxmltree::Node<'_, '_>) -> Vec<SnsImage> {
    let mut out = Vec::new();
    for media in root.descendants() {
        if out.len() == MAX_IMAGES {
            break;
        }
        if !media.is_element() || media.tag_name().name() != "media" {
            continue;
        }
        let kind = child_text(media, "type");
        if !kind.is_empty() && kind != "1" && kind != "2" {
            continue;
        }
        let Some(url) = remote(&child_text(media, "url")) else {
            continue;
        };
        let id = {
            let id = child_text(media, "id");
            if id.is_empty() {
                (out.len() + 1).to_string()
            } else {
                clipped(&id, 64)
            }
        };
        out.push(SnsImage {
            id,
            content_type: content_type(&url),
            thumb_url: remote(&child_text(media, "thumb")).unwrap_or_default(),
            url,
        });
    }
    out
}

fn remote(value: &str) -> Option<String> {
    let value = value.trim();
    if value.len() > MAX_URL || !(value.starts_with("https://") || value.starts_with("http://")) {
        return None;
    }
    if value.chars().any(char::is_whitespace) {
        return None;
    }
    Some(value.to_owned())
}

fn content_type(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    if path.ends_with(".png") {
        "image/png".to_owned()
    } else if path.ends_with(".webp") {
        "image/webp".to_owned()
    } else {
        "image/jpeg".to_owned()
    }
}

fn likes(fields: &[p::Field]) -> Result<Vec<SnsLike>> {
    Ok(reactions(fields, 9, false)?
        .into_iter()
        .map(|item| SnsLike {
            username: item.username,
            created_at: item.created_at,
        })
        .collect())
}

fn reactions(fields: &[p::Field], number: u32, comment: bool) -> Result<Vec<SnsComment>> {
    let mut out = Vec::new();
    for field in fields.iter().filter(|field| field.number == number) {
        let p::Value::Bytes(body) = &field.value else {
            bail!("Invalid moments reaction");
        };
        if let Some(item) = reaction(body, comment)? {
            out.push(item);
        }
    }
    Ok(out)
}

fn reaction(body: &[u8], comment: bool) -> Result<Option<SnsComment>> {
    let fields = p::decode(body)?;
    let Some(username) = name_of(&text_field(&fields, 1)?, "") else {
        return Ok(None);
    };
    let id = varint(&fields, 7)?;
    if comment && id == 0 {
        return Ok(None);
    }
    let reply = varint(&fields, 8)?;
    Ok(Some(SnsComment {
        id,
        username,
        text: if comment {
            clipped(&text_field(&fields, 5)?, MAX_TEXT)
        } else {
            String::new()
        },
        reply_to: (reply != 0).then_some(reply),
        created_at: u32::try_from(varint(&fields, 6)?).unwrap_or(0),
    }))
}

fn varint(fields: &[p::Field], number: u32) -> Result<u64> {
    match p::optional(fields, number)? {
        Some(p::Value::Varint(value)) => Ok(*value),
        None => Ok(0),
        Some(_) => bail!("Invalid moments field"),
    }
}

fn text_field(fields: &[p::Field], number: u32) -> Result<String> {
    match p::optional_data(fields, number)? {
        Some(bytes) => Ok(std::str::from_utf8(bytes).unwrap_or("").to_owned()),
        None => Ok(String::new()),
    }
}

fn name_of(primary: &str, fallback: &str) -> Option<String> {
    let chosen = if primary.is_empty() {
        fallback
    } else {
        primary
    };
    let chosen = chosen.trim();
    if chosen.is_empty()
        || chosen.len() > MAX_NAME
        || chosen
            .chars()
            .any(|item| item.is_control() || item.is_whitespace())
    {
        return None;
    }
    Some(chosen.to_owned())
}

fn clipped(value: &str, max: usize) -> String {
    if value.len() <= max {
        return value.to_owned();
    }
    let mut end = max;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_owned()
}
