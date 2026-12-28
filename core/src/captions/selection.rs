use super::{hearing_impaired, partial};
use crate::language;
use serde_json::Value;
use std::path::{Path, PathBuf};

fn rank(label: &str, locale: &str) -> u8 {
    if language::matches(label, locale) {
        0
    } else if language::matches(label, "en") {
        1
    } else if language::matches(label, "ja") {
        2
    } else {
        3
    }
}

// After an organizer rename the archive still carries the old stem. Only
// consider trailing language/track qualifiers, never a word in the title.
fn label<'a>(name: &'a str, stem: &str, managed: bool) -> &'a str {
    if managed {
        return name;
    }
    if let Some(suffix) = name
        .strip_prefix(stem)
        .and_then(|rest| rest.strip_prefix('.'))
    {
        return suffix;
    }
    let Some((prefix, _)) = name.rsplit_once('.') else {
        return "";
    };
    let mut rest = prefix;
    while let Some((head, qualifier)) = rest.rsplit_once('.') {
        let tag = qualifier.trim_matches(['[', ']', '(', ')']);
        if !(partial(tag)
            || hearing_impaired(tag)
            || !language::tag(tag).is_empty()
            || ["full", "default"]
                .iter()
                .any(|q| tag.eq_ignore_ascii_case(q)))
        {
            break;
        }
        rest = head;
    }
    &prefix[rest.len()..]
}

pub struct Sidecar {
    pub target: bool,
    pub visible: bool,
    pub path: PathBuf,
}

pub fn sidecar_candidates(
    files: Vec<PathBuf>,
    visible: usize,
    stem: &str,
    managed: Option<&Path>,
    generated: Option<&Value>,
    locale: &str,
) -> impl Iterator<Item = Sidecar> + use<> {
    let mut candidates = Vec::new();
    for (index, file) in files.into_iter().enumerate() {
        let Some(name) = file.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        // Re-select from original text on a language change. Chaining a new
        // translation through a previous machine translation compounds errors.
        if let Some(tag) = generated.and_then(|v| v["tag"].as_str())
            && name == format!("mymedia.{tag}.srt")
            && tag != language::tag(locale)
        {
            continue;
        }
        let label = label(name, stem, file.parent() == managed);
        if !partial(label) {
            candidates.push((
                rank(label, locale),
                hearing_impaired(label),
                index < visible,
                file,
            ));
        }
    }
    candidates.sort_by_key(|(priority, hearing, ..)| (*priority, *hearing));
    candidates
        .into_iter()
        .map(|(priority, _, visible, path)| Sidecar {
            target: priority == 0,
            visible,
            path,
        })
}

pub struct Stream {
    pub target: bool,
    pub index: usize,
}

/// Preserve FFmpeg's subtitle-stream numbering even when some codecs are skipped.
pub fn stream_candidates(info: &Value, locale: &str, is_text: fn(&str) -> bool) -> Vec<Stream> {
    let Some(streams) = info["streams"].as_array() else {
        return Vec::new();
    };
    let mut streams: Vec<_> = streams
        .iter()
        .filter(|s| s["codec_type"] == "subtitle")
        .enumerate()
        .take(32)
        .filter(|(_, s)| {
            s["codec_name"].as_str().is_some_and(is_text)
                && !s["tags"]["title"].as_str().is_some_and(partial)
                && s["disposition"]["forced"] != 1
                && s["disposition"]["comment"] != 1
        })
        .map(|(idx, s)| {
            let title = s["tags"]["title"].as_str().unwrap_or_default();
            let tag = s["tags"]["language"].as_str().unwrap_or_default();
            (
                rank(&format!("{tag} {title}"), locale),
                s["disposition"]["hearing_impaired"] == 1 || hearing_impaired(title),
                idx,
            )
        })
        .collect();
    streams.sort_unstable();
    streams
        .into_iter()
        .map(|(priority, _, index)| Stream {
            target: priority == 0,
            index,
        })
        .collect()
}

#[cfg(test)]
#[path = "../../../tests/core/captions/selection.rs"]
mod tests;
