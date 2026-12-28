//! Shooter ticket validation and subtitle decoding without local file access.
use crate::{Cue, Work, language, subtitle_text};
use encoding_rs::{Encoding, GB18030, UTF_8};
use regex::Regex;
use serde_json::Value;
use std::{borrow::Cow, collections::VecDeque, sync::LazyLock};
use url::Url;
pub const API: &str = "https://www.shooter.cn/api/subapi.php";
pub const BAD: &str = "射手字幕格式、语言或时间轴无效";
const MAX_BYTES: usize = 4 * 1024 * 1024;
pub struct Ticket {
    pub url: Url,
    pub delay: i32,
    pub styled: bool,
}

pub fn languages(locale: &str, allow_foreign: bool) -> VecDeque<&'static str> {
    let mut result = VecDeque::new();
    let target = language::tag(locale);
    if target.is_empty() {
        return result;
    }
    for label in ["en", "zh"] {
        if language::matches(label, target) {
            result.push_front(label);
        } else if allow_foreign {
            result.push_back(label);
        }
    }
    result
}

// The nonce contains 16 arbitrary bytes. Never round-trip it through UTF-8,
// accept redirects or pass through unrelated query parameters.
pub fn ticket_url(link: &str) -> Option<Url> {
    static TICKET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A\?fetch=[A-Za-z0-9_-]{32,1024}(?:=|%3[Dd]){0,2}&nonce=(?:[A-Za-z0-9._~+-]|%[A-Fa-f0-9]{2}){16}\z").unwrap()
    });
    let suffix = link.strip_prefix(API)?;
    if link.len() > 2048 || !TICKET.is_match(suffix) {
        return None;
    }
    Url::parse(link).ok()
}

pub fn tickets(bytes: &[u8]) -> Work<VecDeque<Ticket>> {
    if bytes == [0xff] {
        return Ok(VecDeque::new());
    }
    let reply: Value = serde_json::from_slice(bytes).map_err(|_| BAD)?;
    let mut choices = VecDeque::new();
    for row in reply.as_array().ok_or(BAD)?.iter().take(16) {
        let Some([file]) = row["Files"].as_array().map(Vec::as_slice) else {
            continue;
        };
        let Some(delay) = row["Delay"].as_i64().and_then(|d| i32::try_from(d).ok()) else {
            continue;
        };
        let styled = match file["Ext"].as_str().map(str::to_ascii_lowercase).as_deref() {
            Some("srt") => false,
            Some("ass" | "ssa") => true,
            _ => continue,
        };
        let Some(url) = file["Link"].as_str().and_then(ticket_url) else {
            continue;
        };
        if !choices.iter().any(|entry: &Ticket| entry.url == url) {
            choices.push_back(Ticket { url, delay, styled });
        }
    }
    choices.make_contiguous().sort_by_key(|entry| entry.styled);
    choices.truncate(3);
    Ok(choices)
}

pub fn decode(bytes: &[u8]) -> Work<Cow<'_, str>> {
    let text = if let Some((encoding, skip)) = Encoding::for_bom(bytes) {
        encoding.decode_without_bom_handling_and_without_replacement(&bytes[skip..])
    } else {
        UTF_8
            .decode_without_bom_handling_and_without_replacement(bytes)
            .or_else(|| GB18030.decode_without_bom_handling_and_without_replacement(bytes))
    };
    text.filter(|text| text.len() <= MAX_BYTES && !text.contains('\0'))
        .ok_or(BAD)
}

// Older releases use CR line endings and blank lines inside bilingual cues.
// Normalize only the separators. Preserve every line of text and all times
// for the same strict parser used by local subtitles.
pub fn plain(text: &str) -> Work<Vec<Cue>> {
    let mut normalized = String::with_capacity(text.len());
    let mut lines = text
        .split(['\r', '\n'])
        .filter(|line| !line.trim().is_empty())
        .peekable();
    while let Some(line) = lines.next() {
        if line.trim().parse::<u32>().is_ok()
            && lines.peek().is_some_and(|next| next.contains("-->"))
        {
            normalized.push('\n');
        }
        normalized.push_str(line);
        normalized.push('\n');
    }
    crate::parse(normalized.as_bytes())
}

pub fn dialogue(cues: &[Cue], label: &str) -> bool {
    if !subtitle_text::matches(cues, label, false) {
        return false;
    }
    // A Chinese opening credit on an English track is not a translation.
    label != "zh"
        || cues.chunks(cues.len().div_ceil(3)).all(|section| {
            let count = section
                .iter()
                .filter(|cue| cue.text.chars().any(|c| ('㐀'..='鿿').contains(&c)))
                .count();
            count * 3 >= section.len()
        })
}
