//! Exact-identifier page selection and paired subtitle validation.
//! The host supplies its own catalog identifier check.
use crate::{Cue, Work, language, subtitle_text};
use percent_encoding::percent_decode_str;
use regex::Regex;
use scraper::{Html, Selector};
use std::{borrow::Cow, collections::VecDeque, sync::LazyLock};
use url::Url;
pub const ORIGIN: &str = "https://www.subtitlecat.com";
pub const MAX_EDITIONS: usize = 3;
pub const INVALID: &str = "字幕版本或语言无法核实";
pub fn source_url(href: &str) -> Option<Url> {
    let path = match href.strip_prefix(ORIGIN) {
        Some(path) => path.strip_prefix('/')?,
        None => href.strip_prefix('/').unwrap_or(href),
    };
    let (folder, name) = path.strip_prefix("subs/")?.split_once('/')?;
    if !(1..=10).contains(&folder.len())
        || !folder.bytes().all(|b| b.is_ascii_digit())
        || !(1..=250).contains(&name.len())
    {
        return None;
    }
    // Search results use escaped names, download buttons often use literal
    // punctuation. Compare a single decoded segment, never interpret a path.
    let plain = percent_decode_str(name).decode_utf8().ok()?;
    if matches!(plain.as_ref(), "." | "..")
        || plain.trim() != plain
        || plain.contains(['/', '?', '#', '\\', '%'])
        || plain.chars().any(char::is_control)
    {
        return None;
    }
    Url::parse(&format!("{ORIGIN}/{path}")).ok()
}

fn filename(url: &Url) -> Option<Cow<'_, str>> {
    percent_decode_str(url.path_segments()?.next_back()?)
        .decode_utf8()
        .ok()
}

pub fn matches(name: &str, code: &str, verify: fn(&str, &str) -> bool) -> bool {
    static CODE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i-u)[a-z]{2,10}-[0-9]{3,7}").unwrap());
    let mut ids = CODE.find_iter(name);
    ids.next().is_some_and(|id| {
        id.as_str().eq_ignore_ascii_case(code)
            && !name[..id.start()].ends_with(|c: char| c.is_ascii_alphanumeric())
            && !name[id.end()..].starts_with(|c: char| c.is_ascii_alphanumeric())
    }) && ids.next().is_none()
        && verify(name, code)
}

pub fn pages(bytes: &[u8], code: &str, verify: fn(&str, &str) -> bool) -> Work<VecDeque<Url>> {
    let doc = Html::parse_document(std::str::from_utf8(bytes).map_err(|_| INVALID)?);
    let links = Selector::parse("table.sub-table tr td a[href]").unwrap();
    let mut out = VecDeque::new();
    for a in doc.select(&links) {
        let Some(url) = a.attr("href").and_then(source_url) else {
            continue;
        };
        if filename(&url).is_some_and(|file| {
            file.strip_suffix(".html")
                .is_some_and(|name| matches(name, code, verify))
        }) && matches(&a.text().collect::<String>(), code, verify)
            && !out.contains(&url)
        {
            out.push_back(url);
            if out.len() >= MAX_EDITIONS {
                break;
            }
        }
    }
    Ok(out)
}

pub fn candidates(bytes: &[u8], page: &Url, lang: &str) -> Work<(Option<Url>, Option<Url>)> {
    let doc = Html::parse_document(std::str::from_utf8(bytes).map_err(|_| INVALID)?);
    let anchors = Selector::parse("a[id][href]").unwrap();
    let pick = |label: &str| {
        let id = format!("download_{label}");
        let file = format!("{}-{label}.srt", filename(page)?.strip_suffix(".html")?);
        let mut urls = doc
            .select(&anchors)
            .filter(|a| a.attr("id") == Some(&id[..]));
        let url = source_url(urls.next()?.attr("href")?)?;
        (urls.next().is_none() && filename(&url)? == file).then_some(url)
    };
    Ok((pick("ja"), if lang == "ja" { None } else { pick(lang) }))
}

pub fn links(bytes: &[u8], page: &Url, lang: &str) -> Work<(Url, Option<Url>)> {
    let (original, target) = candidates(bytes, page, lang)?;
    Ok((original.ok_or(INVALID)?, target))
}

pub fn paired(source: &[Cue], target: &[Cue]) -> bool {
    source.len() == target.len()
        && source
            .iter()
            .zip(target)
            .all(|(a, b)| a.start == b.start && a.end == b.end)
}

// A few credits or names in the right script must not qualify a whole
// foreign track. Sample every third, including the middle and the ending.
pub fn plausible(cues: &[Cue], locale: &str) -> bool {
    if cues.len() < 7 {
        return false;
    }
    (0..3).all(|i| {
        let part = &cues[i * cues.len() / 3..(i + 1) * cues.len() / 3];
        if !subtitle_text::matches(part, locale, false) {
            return false;
        }
        let range = match language::tag(locale) {
            "zh" | "zh-Hant" => '㐀'..='鿿',
            "ja" => 'ぁ'..='ヿ',
            _ => return true,
        };
        part.iter()
            .filter(|cue| cue.text.chars().any(|ch| range.contains(&ch)))
            .count()
            * 2
            >= part.len()
    })
}

pub fn translation(source: &[Cue], target: &[Cue], locale: &str) -> bool {
    paired(source, target)
        && source
            .iter()
            .zip(target)
            .filter(|(a, b)| a.text.trim() != b.text.trim())
            .count()
            * 2
            > source.len()
        && plausible(target, locale)
}
