//! Subtitle classification and language handling. The host supplies file
//! metadata and codecs and keeps control of local file access.
use crate::language;
use ferrous_opencc::{OpenCC, config::BuiltinConfig};
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;
use std::sync::LazyLock;

pub use inventory::{Inventory, ManagedTracks, SidecarKind, index};
pub use review::{Review, review_frames};
pub use selection::{sidecar_candidates, stream_candidates};
pub use translation::{apply_translation, validate_translation};

mod inventory;
mod review;
mod selection;
mod translation;

pub fn simplified(text: &str, ass: bool) -> String {
    static CC: LazyLock<OpenCC> =
        LazyLock::new(|| OpenCC::from_config(BuiltinConfig::T2s).expect("embedded T2S"));
    convert(text, ass, &CC)
}

pub fn localized(text: &str, ass: bool, locale: &str) -> String {
    if !language::chinese(locale) {
        return text.to_owned();
    }
    if !language::traditional(locale) {
        return simplified(text, ass);
    }
    static TW: LazyLock<OpenCC> =
        LazyLock::new(|| OpenCC::from_config(BuiltinConfig::S2tw).expect("embedded S2TW"));
    static HK: LazyLock<OpenCC> =
        LazyLock::new(|| OpenCC::from_config(BuiltinConfig::S2hk).expect("embedded S2HK"));
    let hk = locale
        .rsplit(['-', '_'])
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("hk"));
    convert(text, ass, if hk { &HK } else { &TW })
}

fn convert(text: &str, ass: bool, converter: &OpenCC) -> String {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{[^}]*\}|<[^>]*>").unwrap());
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let mut start = 0;
        if ass {
            let Some((offset, _)) = line.match_indices(',').nth(8).filter(|_| {
                line.get(..9)
                    .is_some_and(|s| s.eq_ignore_ascii_case("Dialogue:"))
            }) else {
                out.push_str(line);
                continue;
            };
            start = offset + 1;
            out.push_str(&line[..start]);
        }
        while let Some(tag) = TAG.find_at(line, start) {
            out.push_str(&converter.convert(&line[start..tag.start()]));
            out.push_str(tag.as_str());
            start = tag.end();
        }
        out.push_str(&converter.convert(&line[start..]));
    }
    out
}

pub fn folder(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            matches!(
                name.to_ascii_lowercase().as_str(),
                "subs" | "sub" | "subtitles" | "字幕"
            )
        })
}
pub fn belongs_to_sibling(path: &Path, longer: &HashSet<String>) -> bool {
    path.file_name()
        .and_then(|s| s.to_str())
        .is_none_or(|name| {
            name.match_indices(['.', '-'])
                .any(|(i, _)| longer.contains(&name[..i]))
        })
}

// Classify only the suffix after the matching video stem. Chinese takes
// precedence over other languages on bilingual tracks.
pub fn chinese(name: &str) -> &'static str {
    let name = name.to_ascii_lowercase();
    if language::chinese_label(&name) {
        return "yes";
    }
    // A bare "it" can also be an English title or part of a release name.
    // Only accept Italian in a complete subtitle label, including archived
    // names such as "Film.full.ita.srt".
    let mut other = name.rsplit_once('.').is_some_and(|(tags, _)| {
        let tags = tags.strip_prefix('.').unwrap_or(tags);
        let language = tags.rsplit_once(".full.").map_or(tags, |(_, tag)| tag);
        foreign_track(language)
    });
    for word in name.split(|c: char| !c.is_alphanumeric()) {
        other |= foreign_tag(word);
    }
    if other { "no" } else { "unknown" }
}

pub fn foreign_track(tags: &str) -> bool {
    let language = tags.strip_prefix("full.").unwrap_or(tags);
    // This is also the allowlist for moving sidecars during file organization.
    // Keep Romanian codes out of the free-text matcher: "Rum" can be a title.
    let code = |tag: &str| foreign_tag(tag) || matches!(tag, "it" | "hi" | "ro" | "ron" | "rum");
    language == "ita"
        || code(language)
        || language
            .split_once(['-', '_'])
            .is_some_and(|(base, region)| {
                region.len() == 2 && region.bytes().all(|b| b.is_ascii_alphabetic()) && code(base)
            })
}

fn foreign_tag(word: &str) -> bool {
    matches!(
        word,
        "en" | "eng"
            | "ja"
            | "jap"
            | "jpn"
            | "ko"
            | "kor"
            | "fr"
            | "fra"
            | "fre"
            | "de"
            | "deu"
            | "ger"
            | "es"
            | "spa"
            | "ru"
            | "rus"
            | "jp"
            | "pt"
            | "por"
            | "pob"
            | "th"
            | "tha"
            | "hin"
    )
}

pub fn partial(label: &str) -> bool {
    // Chinese track labels often join the language and qualifier with no
    // separator. Match a whole qualifier, so 非强制 and 含强制字幕 stay usable.
    static CHINESE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?x)^
            (?:[简簡繁](?:[体體](?:中文)?|中(?:文)?)|中文|中英[双雙][语語])?
            (?:字幕)?
            (?:
                (?:[仅僅只][有含]?)?(?:[强強]制(?:翻[译譯]|[对對]白)?|招牌|[标標]牌|字幕牌)
              | [仅僅只][有含]?(?:[画畫]面文字|[标標][识識]|外[语語]|歌[词詞]|特效)
              | (?:[导導]演)?解[说說]|[导導]演[评評][论論]|[导導][评評]
            )
            (?:字幕)?(?:[轨軌]|版)?$",
        )
        .unwrap()
    });
    label.split(|c: char| !c.is_alphanumeric()).any(|word| {
        if word.is_ascii() {
            ["forced", "commentary", "signs"]
                .iter()
                .any(|marker| word.eq_ignore_ascii_case(marker))
        } else {
            word == "特效" || CHINESE.is_match(word)
        }
    })
}

pub fn hearing_impaired(label: &str) -> bool {
    let label = label.to_ascii_lowercase();
    [
        "hearing impaired",
        "hearing_impaired",
        "hearing-impaired",
        "sdh",
        "听障",
        "聽障",
    ]
    .iter()
    .any(|marker| label.contains(marker))
}

pub fn embedded(tracks: &Value, locale: &str) -> bool {
    tracks.as_array().is_some_and(|tracks| {
        tracks.iter().any(|track| {
            track["kind"] == "subtitle"
                && track["disposition"]["forced"] != 1
                && track["disposition"]["comment"] != 1
                && !track["title"].as_str().is_some_and(partial)
                && ["language", "title"].iter().any(|key| {
                    track[key]
                        .as_str()
                        .is_some_and(|label| language::matches(label, locale))
                })
        })
    })
}

// This only identifies candidates. Import code verifies ownership and
// the digest again against the file before archiving a previous language.
pub fn managed_tag(name: &str) -> Option<&str> {
    let (stem, ext) = name.rsplit_once('.')?;
    let (prefix, tag) = stem.rsplit_once('.')?;
    let canonical = language::tag(tag);
    if canonical.is_empty() {
        return None;
    }
    if prefix == "mymedia" {
        return (ext == "srt" && tag == canonical).then_some(tag);
    }
    let hash = prefix
        .strip_suffix(".sdh")
        .unwrap_or(prefix)
        .strip_prefix("import-")?;
    let expected = if canonical == "zh" {
        "zh-Hans"
    } else {
        canonical
    };
    (tag == expected && hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(tag)
}

#[cfg(test)]
#[path = "../../../tests/core/captions/tests.rs"]
mod tests;

pub fn legacy_embedded(locale: &str, chinese_track: bool, has_tracks: bool) -> bool {
    !has_tracks && chinese_track && crate::language::chinese(locale)
}
