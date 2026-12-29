use crate::{
    Cue, language, parse, subtitle_text,
    timing::review::{Track, Translation},
    timing::within,
};
use serde_json::{Value, json};

pub fn bitmap_matches(label: &str, locale: &str) -> bool {
    let label = label.to_ascii_lowercase();
    let tag = label.trim_end_matches(".sup");
    if language::traditional(locale) {
        [
            "zh-tw", "zh-hk", "zh-hant", "cht", "tc", "繁体", "繁體", "繁中",
        ]
        .contains(&tag)
    } else if language::chinese(locale) {
        ["zh-cn", "zh-hans", "chs", "sc", "简体", "简中"].contains(&tag)
    } else {
        language::matches(label.as_str(), locale)
    }
}

// None means leave the source untouched. Only a reliable, timed foreign track
// may go into the original archive without also publishing an active copy.
pub fn checked_subrip(bytes: &[u8], duration: f64, locale: &str, labelled: bool) -> Option<bool> {
    let cues = parse(bytes).ok()?;
    if !within(&cues, duration, 0) {
        return None;
    }
    if labelled {
        return subtitle_text::dialogue(&cues, locale, true).then_some(true);
    }
    let source = subtitle_text::detected(&cues)?;
    Some(language::matches(source, locale))
}

pub fn import_name(output: &[u8], locale: &str, hearing: bool, ext: &str) -> String {
    let tag = match language::tag(locale) {
        "zh" => "zh-Hans",
        tag => tag,
    };
    let digest = blake3::hash(output).to_hex();
    let variant = if hearing { ".sdh" } else { "" };
    format!("import-{}{variant}.{tag}.{ext}", &digest[..16])
}

pub fn select(
    bytes: &[u8],
    duration: f64,
    suffix: &str,
    locale: &str,
    unknown: bool,
    subrip: bool,
    bitmap: bool,
) -> Option<bool> {
    let mut selected = language::matches(suffix, locale);
    if subrip && (unknown || selected) {
        // Leave invalid or ambiguous files in place. Reserving their archive
        // name would prevent importing a corrected copy on the next scan.
        selected = checked_subrip(bytes, duration, locale, !unknown)?;
    } else if unknown {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return None;
        };
        if bitmap
            || text.chars().any(|ch| ('ぁ'..='ヿ').contains(&ch))
            || text
                .chars()
                .filter(|ch| ('一'..='鿿').contains(ch))
                .take(20)
                .count()
                < 20
        {
            return None;
        }
        selected = language::chinese(locale);
    }
    Some(selected)
}
pub fn contains_chinese(text: &str) -> bool {
    text.chars().any(|ch| ('一'..='鿿').contains(&ch))
}
pub fn owned(
    name: &str,
    tag: &str,
    bytes: &[u8],
    locale: &str,
    replacement: bool,
    generated: &Value,
) -> bool {
    if language::tag(tag) == language::tag(locale) || language::tag(locale).is_empty() {
        return false;
    }
    let hash = blake3::hash(bytes).to_hex();
    if name.starts_with("mymedia.") {
        // The publisher handles language changes that still need a translation.
        return replacement && generated["tag"] == tag && generated["digest"] == hash.as_str();
    }
    name.strip_prefix("import-")
        .is_some_and(|tail| tail.starts_with(&hash[..16]))
}
pub fn timing_enabled(provider: &str, review: bool, import: bool) -> bool {
    provider != "av" && review && import
}
pub fn arriving(enabled: bool, problem: &str, moved: bool, known: bool) -> bool {
    enabled && problem.is_empty() && !moved && !known
}
pub fn stop(have_backup: bool, target: bool) -> bool {
    have_backup && !target
}
pub enum Decision {
    Reject,
    Skip,
    Inspect(bool),
}
pub fn decide(cues: &[Cue], locale: &str, target: bool, translation: &mut Translation) -> Decision {
    let matched = subtitle_text::dialogue(cues, locale, target);
    if target && !matched {
        Decision::Reject
    } else if translation.accepts(matched) {
        Decision::Inspect(matched)
    } else {
        Decision::Skip
    }
}
pub fn prefer(track: Track, backup: &mut Option<Track>) -> Option<Track> {
    if track.matched {
        Some(track)
    } else {
        backup.get_or_insert(track);
        None
    }
}
pub fn identity(mut fields: Value) -> Option<Value> {
    if fields["eligible"] != true {
        return None;
    }
    let map = fields.as_object_mut()?;
    map.remove("eligible");
    map.remove("pending");
    let raw = map.remove("year").unwrap_or_default();
    let date = map.remove("date").unwrap_or_default();
    let year = raw
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| date.as_str()?.get(..4))
        .unwrap_or_default();
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    map.insert(
        "year".into(),
        json!(if year.len() == 4 && digits(year) {
            year.parse::<i32>().ok()
        } else {
            None
        }),
    );
    for (key, limit) in [("season", 3), ("episode", 4)] {
        let s = fields[key].as_str().unwrap_or_default();
        fields[key] = json!(if s.is_empty() {
            0
        } else if s.len() <= limit && digits(s) {
            s.parse::<i32>().unwrap_or(-1)
        } else {
            -1
        });
    }
    Some(fields)
}
pub fn failure_notice(
    status: &str,
    provider: &str,
    path: &str,
    stage: &str,
    detail: &str,
) -> Option<(&'static str, String)> {
    if status != "failed" {
        return None;
    }
    let (name, reason) = if provider == "av" {
        ("番号影片".into(), "请在后台查看失败原因".into())
    } else {
        let name = path
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .chars()
            .take(120)
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>();
        (
            name,
            if detail.is_empty() {
                "未返回错误信息".to_owned()
            } else {
                detail.chars().take(240).collect()
            },
        )
    };
    let stage = if stage.is_empty() {
        "字幕处理"
    } else {
        stage
    };
    Some(("字幕处理失败", format!("{name}\n{stage} · {reason}")))
}

#[cfg(test)]
#[path = "../../tests/core/intake.rs"]
mod tests;
