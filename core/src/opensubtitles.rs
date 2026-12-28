//! Rank fingerprint hits and validate provider download links.
use crate::language;
use serde_json::Value;
use std::collections::HashSet;
use url::Url;
const MAX_DOWNLOADS: usize = 3;

pub struct Candidate {
    pub id: u64,
    pub label: String,
    pub matched: bool,
}

pub fn candidates(reply: &Value, locale: &str, allow_foreign: bool) -> Vec<Candidate> {
    let languages = [
        "ja", "en", "ko", "fr", "es", "de", "zh-cn", "zh", "zh-tw", "it", "pt", "pt-br", "ru",
        "th", "hi",
    ];
    let mut ranked: Vec<_> = reply["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let attr = &item["attributes"];
            if attr["moviehash_match"] != true
                || attr["foreign_parts_only"] == true
                || attr["machine_translated"] == true
                || attr["ai_translated"] == true
            {
                return None;
            }
            let tag = attr["language"].as_str()?;
            if language::tag(tag).is_empty() {
                return None;
            }
            let rank = if tag.eq_ignore_ascii_case(locale) {
                0
            } else if language::matches(tag, locale) {
                // Chinese script variants are already compatible here.
                1
            } else if allow_foreign {
                2 + languages
                    .iter()
                    .position(|lang| tag.eq_ignore_ascii_case(lang))?
            } else {
                return None;
            };
            let [file] = attr["files"].as_array()?.as_slice() else {
                return None;
            };
            let id = file["file_id"].as_u64().filter(|id| *id > 0)?;
            Some((rank, attr["hearing_impaired"] == true, id, tag))
        })
        .collect();
    ranked.sort_by_key(|&(rank, hearing, _, _)| (rank, hearing));
    let mut seen = HashSet::new();
    ranked
        .into_iter()
        .filter(|(_, _, id, _)| seen.insert(*id))
        .take(MAX_DOWNLOADS)
        .map(|(rank, _, id, label)| Candidate {
            id,
            label: label.into(),
            matched: rank < 2,
        })
        .collect()
}

pub fn trusted(link: &Url) -> bool {
    link.scheme() == "https"
        && link.port().is_none()
        && link.username().is_empty()
        && link.password().is_none()
        && link.host_str().is_some_and(|h| {
            ["opensubtitles.com", "opensubtitles.org"]
                .iter()
                .any(|domain| h == *domain || h.ends_with(&format!(".{domain}")))
        })
}
