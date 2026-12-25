//! Allowlisted mail markup and in-message raster images.
use super::{Attachment, Source, storage};
use crate::modules::mail::AttachmentAvailability;
use ammonia::{Builder, Url, UrlRelative};
use base64::{Engine, engine::general_purpose::STANDARD};
use percent_encoding::percent_decode_str;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::Mutex,
};
use zeroize::Zeroizing;

const MAX_BITMAP: usize = 768 * 1024;
const MAX_INLINE_HTML: usize = 3 * 1024 * 1024;
const MAX_INLINE_IMAGES: usize = 24;

fn raster_type(value: &str) -> Option<&'static str> {
    match value
        .split(';')
        .next()?
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "image/png" => Some("image/png"),
        "image/jpeg" => Some("image/jpeg"),
        "image/gif" => Some("image/gif"),
        "image/webp" => Some("image/webp"),
        _ => None,
    }
}

pub(super) fn eligible_bitmap(value: &Attachment) -> bool {
    value.availability == AttachmentAvailability::Stored
        && value.blob.is_some()
        && (1..=MAX_BITMAP as u64).contains(&value.byte_length)
        && raster_type(&value.content_type).is_some()
}

fn bitmap_signature(kind: &str, bytes: &[u8]) -> bool {
    match kind {
        "image/png" => {
            bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.get(12..16) == Some(b"IHDR")
        }
        "image/jpeg" => {
            bytes.starts_with(b"\xff\xd8\xff")
                && bytes
                    .windows(2)
                    .rposition(|w| w == b"\xff\xd9")
                    .is_some_and(|i| {
                        bytes[i + 2..]
                            .iter()
                            .all(|b| matches!(b, 0 | 255 | 9 | 10 | 13 | 32))
                    })
        }
        "image/gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        _ => false,
    }
}

fn content_id(value: &str) -> Option<&str> {
    let value = value.trim();
    let value = value
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(value);
    (!value.is_empty()
        && value.len() <= 256
        && value
            .bytes()
            .all(|c| c.is_ascii_graphic() && !b"<>".contains(&c)))
    .then_some(value)
}

fn inline_images(mime: &[u8], attachments: &[Attachment]) -> HashMap<String, String> {
    let Some(message) = mail_parser::MessageParser::default().parse(mime) else {
        return HashMap::new();
    };
    let retained: Vec<_> = attachments
        .iter()
        .filter_map(|part| {
            Some((
                part.blob.as_deref()?,
                raster_type(&part.content_type)?,
                part.byte_length,
            ))
        })
        .collect();
    let mut images = HashMap::new();
    let mut seen = HashSet::new();
    let mut encoded_budget = MAX_INLINE_HTML;
    for part in message.attachments() {
        let Some(cid) = part.content_id().and_then(content_id) else {
            continue;
        };
        if !seen.insert(cid) {
            images.remove(cid);
            continue;
        }
        let Some(mime) = part
            .content_type()
            .and_then(|value| raster_type(&format!("{}/{}", value.ctype(), value.subtype()?)))
        else {
            continue;
        };
        let expected = part.decoded_len();
        if expected > MAX_BITMAP
            || images.len() >= MAX_INLINE_IMAGES
            || !retained
                .iter()
                .any(|(_, kind, length)| *kind == mime && *length == expected as u64)
        {
            continue;
        }
        let (bytes, problems) = part.decoded_checked();
        if !problems.is_empty() || bytes.len() != expected || !bitmap_signature(mime, &bytes) {
            continue;
        }
        // MIME and a matching stored attachment must agree on the actual bytes.
        let hash = storage::hash_bytes(&bytes);
        if !retained
            .iter()
            .any(|candidate| *candidate == (hash.as_str(), mime, bytes.len() as u64))
        {
            continue;
        }
        let uri = format!("data:{mime};base64,{}", STANDARD.encode(&bytes));
        if let Some(remaining) = encoded_budget.checked_sub(uri.len()) {
            encoded_budget = remaining;
            images.insert(cid.to_owned(), uri);
        }
    }
    images
}

fn absolute_url(value: &str, image: bool) -> Option<String> {
    if value.len() > 4096 || value.chars().any(char::is_control) {
        return None;
    }
    let parsed = Url::parse(value.trim()).ok()?;
    let web = matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().is_some()
        && parsed.username().is_empty()
        && parsed.password().is_none();
    if (image && web && parsed.scheme() == "https")
        || (!image && (web || parsed.scheme() == "mailto"))
    {
        Some(parsed.into())
    } else {
        None
    }
}

pub(super) fn document(source: Source, external_images: bool) -> String {
    let images = source.mime.map_or_else(HashMap::new, |mime| {
        inline_images(&Zeroizing::new(mime), &source.attachments)
    });
    let inline_budget = Mutex::new(MAX_INLINE_HTML);
    let mut builder = Builder::new();
    builder
        .tags(
            [
                "a",
                "abbr",
                "b",
                "blockquote",
                "br",
                "caption",
                "code",
                "dd",
                "del",
                "div",
                "dl",
                "dt",
                "em",
                "h1",
                "h2",
                "h3",
                "h4",
                "h5",
                "h6",
                "hr",
                "i",
                "img",
                "li",
                "ol",
                "p",
                "pre",
                "s",
                "small",
                "span",
                "strong",
                "sub",
                "sup",
                "table",
                "tbody",
                "td",
                "tfoot",
                "th",
                "thead",
                "tr",
                "u",
                "ul",
            ]
            .into(),
        )
        .clean_content_tags(
            [
                "script", "style", "template", "form", "iframe", "object", "svg", "math",
                "noscript",
            ]
            .into(),
        )
        .generic_attributes(["dir", "lang", "style", "title"].into())
        .tag_attributes(
            [
                ("a", ["href"].into()),
                ("img", ["alt", "src"].into()),
                ("td", ["colspan", "rowspan"].into()),
                ("th", ["colspan", "rowspan", "scope"].into()),
            ]
            .into(),
        )
        .set_tag_attribute_value("a", "target", "_blank")
        .link_rel(Some("noopener noreferrer"))
        .url_schemes(["http", "https", "mailto", "cid"].into())
        .url_relative(UrlRelative::Deny)
        .filter_style_properties(
            [
                "background-color",
                "border-color",
                "border-style",
                "border-width",
                "color",
                "font-family",
                "font-size",
                "font-style",
                "font-weight",
                "line-height",
                "padding",
                "text-align",
                "text-decoration",
                "vertical-align",
                "white-space",
            ]
            .into(),
        )
        .attribute_filter(
            move |element, attribute, value| match (element, attribute) {
                ("a", "href") => absolute_url(value, false).map(Cow::Owned),
                ("img", "src")
                    if value
                        .get(..4)
                        .is_some_and(|p| p.eq_ignore_ascii_case("cid:")) =>
                {
                    let id = percent_decode_str(&value[4..]).decode_utf8().ok()?;
                    let uri = images.get(content_id(&id)?)?;
                    let mut remaining = inline_budget.lock().ok()?;
                    *remaining = remaining.checked_sub(uri.len())?;
                    Some(Cow::Owned(uri.clone()))
                }
                ("img", "src") if external_images => absolute_url(value, true).map(Cow::Owned),
                ("img", "src") => None,
                (_, "style")
                    if value.len() > 2048
                        || value.contains(['\\', '@'])
                        || value.to_ascii_lowercase().contains("url(") =>
                {
                    None
                }
                _ if value.len() > 4096 => None,
                _ => Some(Cow::Borrowed(value)),
            },
        );
    let body = builder.clean(&Zeroizing::new(source.html));
    // Preserve the light canvas for messages that supply their own foreground or background colors.
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>邮件 HTML 预览</title><style>body{{margin:12px;font:14px/1.5 system-ui,sans-serif;overflow-wrap:anywhere}}\
         body{{background:white;color:black}}\
         body:not(:has([style*='color' i])){{color-scheme:dark;background:#1D2532;color:#E8EDF6}}\
         body:not(:has([style*='color' i])) a{{color:#A7AEFF}}\
         img{{max-width:100%;height:auto}} table{{max-width:100%}} pre{{white-space:pre-wrap}}</style></head><body>{body}</body></html>"
    )
}

#[test]
fn jpeg_padding() {
    assert!(bitmap_signature(
        "image/jpeg",
        b"\xff\xd8\xff\x11\xff\xd9\0\xff "
    ));
    assert!(!bitmap_signature("image/jpeg", b"\xff\xd8\xff\x11"));
}
