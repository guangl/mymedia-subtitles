//! Archive inventory, constrained redirect targets and transfer checks.
use crate::{Cue, Work, language};
use md5::{Digest, Md5};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;
use url::Url;
pub const BAD: &str = "档案字幕与索引不一致或内容无效";
pub const MAX_DOWNLOADS: usize = 3;

pub struct Candidate {
    pub label: &'static str,
    pub matched: bool,
    pub source: String,
}

pub fn url(path: &str) -> Url {
    let mut endpoint = Url::parse("https://archive.org/").unwrap();
    endpoint.set_path(path);
    endpoint
}

// Only IA's HTTPS storage mirrors may serve the exact same indexed SRT.
// Search/metadata redirects, signed URLs and unrelated paths are not followed.
pub fn mirror(original: &Url, location: &str) -> Option<Url> {
    static HOST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:ia|dn)[0-9]{3,12}(?:\.[a-z]{2})?\.archive\.org$").unwrap()
    });
    let tail = original.path().strip_prefix("/download/")?;
    let next = Url::parse(location).ok()?;
    let (disk, path) = next.path().strip_prefix('/')?.split_once("/items/")?;
    (next.scheme() == "https"
        && HOST.is_match(next.host_str()?)
        && next.port().is_none()
        && next.username().is_empty()
        && next.password().is_none()
        && next.fragment().is_none()
        && next.query().is_none()
        && !disk.is_empty()
        && disk.bytes().all(|c| c.is_ascii_digit())
        && path == tail
        && path.ends_with(".srt"))
    .then_some(next)
}

pub struct Track {
    pub candidate: Candidate,
    pub rank: u8,
    pub url: Url,
    pub size: usize,
    checksum: u128,
}

impl Track {
    pub fn parse(self, bytes: &[u8]) -> Work<(Candidate, Vec<Cue>)> {
        // IA's published MD5 is an extra transfer check, never evidence of identity.
        if self.size != bytes.len()
            || self.checksum != u128::from_be_bytes(Md5::digest(bytes).into())
        {
            return Err(BAD);
        }
        Ok((self.candidate, crate::parse(bytes)?))
    }
}

// Derive the URL only from a verified item identifier and a language suffix.
// In particular, do not guess a language for a bare SRT, take ASR output,
// unpack archives or follow an arbitrary URL in the item's metadata.
fn track(row: &Value, id: &str, target: &str, allow_foreign: bool) -> Option<Track> {
    if row["source"] != "original" || !row["private"].is_null() {
        return None;
    }
    let name = row["name"].as_str()?;
    let suffix = name
        .strip_prefix(id)?
        .strip_prefix(['.', '-', '_'])?
        .strip_suffix(".srt")?;
    if suffix.len() > 12
        || !suffix
            .bytes()
            .all(|b| b.is_ascii_alphabetic() || b == b'-' || b == b'_')
    {
        return None;
    }
    let normalized = suffix.to_ascii_lowercase().replace('_', "-");
    if normalized.contains('-')
        && !matches!(
            normalized.as_str(),
            "zh-cn" | "zh-hans" | "zh-hant" | "zh-tw" | "zh-hk" | "pt-br" | "en-us" | "en-gb"
        )
    {
        return None;
    }
    let label = language::tag(&normalized);
    if label.is_empty() {
        return None;
    }
    let rank = if label == target {
        0
    } else if language::chinese(label) && language::chinese(target) {
        1
    } else if !allow_foreign {
        return None;
    } else if label == "en" {
        2
    } else {
        3
    };
    let size = row["size"].as_str()?.parse::<usize>().ok()?;
    let checksum = row["md5"].as_str()?;
    if !(1..=4 * 1024 * 1024).contains(&size)
        || checksum.len() != 32
        || !checksum.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    Some(Track {
        candidate: Candidate {
            label,
            matched: rank < 2,
            source: format!("https://archive.org/details/{id}"),
        },
        rank,
        url: url(&format!("/download/{id}/{name}")),
        size,
        checksum: u128::from_str_radix(checksum, 16).ok()?,
    })
}

pub fn valid_item(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 100
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
        && !id.contains("..")
}

pub fn tracks(item: &Value, id: &str, locale: &str, allow_foreign: bool) -> Vec<Track> {
    if !valid_item(id) {
        return Vec::new();
    }
    let target = language::tag(locale);
    let mut tracks = Vec::new();
    for row in item["files"].as_array().into_iter().flatten().take(1024) {
        if let Some(track) = track(row, id, target, allow_foreign)
            && !tracks.iter().any(|old: &Track| old.url == track.url)
        {
            tracks.push(track);
            tracks.sort_by_key(|choice| choice.rank);
            tracks.truncate(MAX_DOWNLOADS);
        }
    }
    tracks
}
