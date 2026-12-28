use super::MAX_ITEMS;
use chrono::{Datelike, NaiveDate};
use ferrous_opencc::{OpenCC, config::BuiltinConfig};

use crate::archive::{url, valid_item};
use regex::Regex;
use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;
use std::{collections::VecDeque, sync::LazyLock};

/// A verified catalogue identity. The guard is opaque and used only on acceptance.
#[derive(Deserialize)]
pub struct Metadata {
    pub(super) kind: String,
    pub(super) provider: String,
    pub(super) external_id: String,
    pub(super) series: String,
    pub(super) original: String,
    pub(super) year: i32,
    pub(super) season: i32,
    pub(super) episode: i32,
    pub(super) guard: String,
}

pub(super) struct Release {
    titles: Vec<String>,
    year: i32,
    episode: Option<(i32, i32)>,
}

// Use only bounded title words in a quoted Archive query. Reject paths and
// filename-like inputs, even if they appear in an alias supplied by a scraper.
fn title(raw: &str) -> Option<String> {
    if raw.len() > 240
        || raw.chars().any(char::is_control)
        || raw.contains(['/', '\\', '<', '>', '[', ']', '@', '%', '#', '='])
        || raw.to_ascii_lowercase().ends_with(".srt")
        || raw.rsplit_once('.').is_some_and(|(_, ext)| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "mp4"
                    | "m4v"
                    | "mov"
                    | "mkv"
                    | "webm"
                    | "ts"
                    | "m2ts"
                    | "mpeg"
                    | "mpg"
                    | "vob"
                    | "avi"
                    | "flv"
                    | "wmv"
                    | "m2v"
                    | "h264"
                    | "264"
                    | "h265"
                    | "265"
                    | "hevc"
                    | "iso"
                    | "m3u8"
                    | "m3u"
            )
        })
    {
        return None;
    }
    let words = raw
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (words.chars().count() >= 2 && words.chars().any(char::is_alphabetic)).then_some(words)
}

fn licensed(row: &Value) -> bool {
    static LICENSE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^https?://creativecommons\.org/(?:publicdomain/(?:zero|mark)/1\.0|licenses/(?:publicdomain|by(?:-sa)?/(?:[1-4]\.0|2\.5)))/?$").unwrap()
    });
    row["licenseurl"]
        .as_str()
        .is_some_and(|url| LICENSE.is_match(url))
        && ["access-restricted-item", "is_dark", "private"]
            .iter()
            .all(|key| row[*key].is_null() || row[*key] == false || row[*key] == "false")
}

impl Release {
    pub(super) fn new(t: &Metadata) -> Option<Self> {
        let id = if t.provider == "imdb" {
            t.external_id.strip_prefix("tt").unwrap_or(&t.external_id)
        } else {
            &t.external_id
        };
        let digits = match t.provider.as_str() {
            "wikidata" => id.strip_prefix('Q')?,
            "tmdb" | "tvmaze" | "imdb" | "bangumi" => id,
            _ => return None,
        };
        if !digits.bytes().all(|b| b.is_ascii_digit())
            || !digits.parse::<u64>().is_ok_and(|v| v > 0)
            || t.guard.is_empty()
        {
            return None;
        }
        if !(1870..=2100).contains(&t.year) {
            return None;
        }
        let episode = match (t.kind.as_str(), t.season, t.episode) {
            ("movie" | "documentary", 0, 0) => None,
            ("tv" | "series" | "anime" | "documentary", 1..=999, 1..=9999) => {
                Some((t.season, t.episode))
            }
            _ => return None,
        };
        let mut titles = Vec::new();
        for label in [Some(title(&t.series)?), title(&t.original)]
            .into_iter()
            .flatten()
        {
            let mut add = |word: String| {
                if !titles
                    .iter()
                    .any(|s: &String| s.eq_ignore_ascii_case(&word))
                {
                    titles.push(word);
                }
            };
            if label.chars().any(|ch| ('㐀'..='鿿').contains(&ch)) {
                static CN: LazyLock<OpenCC> = LazyLock::new(|| {
                    OpenCC::from_config(BuiltinConfig::T2s).expect("embedded T2S")
                });
                static TW: LazyLock<OpenCC> = LazyLock::new(|| {
                    OpenCC::from_config(BuiltinConfig::S2tw).expect("embedded S2TW")
                });
                add(CN.convert(&label));
                add(TW.convert(&label));
            }
            add(label);
        }
        Some(Self {
            titles,
            year: t.year,
            episode,
        })
    }

    pub(super) fn query(&self) -> Url {
        let names = self
            .titles
            .iter()
            .map(|s| format!(r#"title:"{s}""#))
            .collect::<Vec<_>>()
            .join(" OR ");
        let mut query = format!("mediatype:movies AND year:{} AND ({names})", self.year);
        if let Some((season, episode)) = self.episode {
            query.push_str(&format!(r#" AND title:"S{season:02}E{episode:02}""#));
        }
        let mut url = url("/advancedsearch.php");
        url.query_pairs_mut().extend_pairs([
            ("q", query.as_str()),
            ("fl[]", "identifier,title,year,licenseurl"),
            ("rows", "8"),
            ("output", "json"),
        ]);
        url
    }

    // A series requires one unambiguous season/episode at the end of both
    // the public title and file stem. Never apply a season pack to one file.
    fn edition<'a>(&self, text: &'a str) -> Option<&'a str> {
        static PART: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)s([0-9]{1,3})e([0-9]{1,4})").unwrap());
        match (self.episode, PART.captures(text)) {
            (None, None) => Some(text),
            (Some((season, episode)), Some(m))
                if m.get(0)?.end() == text.len()
                    && m[1].parse::<i32>().ok()? == season
                    && m[2].parse::<i32>().ok()? == episode =>
            {
                text[..m.get(0)?.start()].strip_suffix([' ', '.', '_', '-'])
            }
            _ => None,
        }
    }

    fn matches(&self, raw: &str) -> bool {
        if raw.len() > 512 {
            return false;
        }
        let Some(name) = self.edition(raw.trim()) else {
            return false;
        };
        let year = format!(" ({})", self.year);
        let name = name.strip_suffix(&year).unwrap_or(name);
        let known = |value: &str| {
            title(value).is_some_and(|s| self.titles.iter().any(|v| v.eq_ignore_ascii_case(&s)))
        };
        if known(name) {
            return true;
        }
        // An alternate-script title in parentheses, never a loose substring
        // or a sequel/remake with a different number.
        let Some((a, b)) = name.strip_suffix(')').and_then(|s| s.split_once(" (")) else {
            return false;
        };
        let han = |s: &str| s.chars().any(|c| ('㐀'..='鿿').contains(&c));
        let alternate = |alias: &str| {
            alias.chars().all(|ch| ch.is_alphabetic() || ch == ' ')
                && alias.chars().filter(|ch| ch.is_alphabetic()).count() >= 2
                && !self.titles.iter().any(|title| han(title) == han(alias))
        };
        !b.contains(['(', ')'])
            && !a.contains(['(', ')'])
            && ((known(a) && (known(b) || alternate(b))) || (known(b) && alternate(a)))
    }

    pub(super) fn items(&self, reply: &Value) -> VecDeque<String> {
        let mut ids = VecDeque::new();
        for row in reply["response"]["docs"]
            .as_array()
            .into_iter()
            .flatten()
            .take(8)
        {
            if let Some(id) = row["identifier"].as_str()
                && valid_item(id)
                && self.edition(id).is_some()
                && !id.split(['.', '_', '-']).any(|word| {
                    word.len() == 4
                        && word
                            .parse::<i32>()
                            .is_ok_and(|n| (1870..=2100).contains(&n) && n != self.year)
                })
                && row["year"] == self.year
                && licensed(row)
                && row["title"].as_str().is_some_and(|name| self.matches(name))
                && !ids.iter().any(|known| known == id)
            {
                ids.push_back(id.to_owned());
                if ids.len() >= MAX_ITEMS {
                    break;
                }
            }
        }
        ids
    }

    pub(super) fn accepts(&self, row: &Value, id: &str) -> bool {
        let year = self.year.to_string();
        row["identifier"] == id
            && row["mediatype"] == "movies"
            && licensed(row)
            && row["title"].as_str().is_some_and(|s| self.matches(s))
            && row["date"].as_str().is_some_and(|d| {
                d == year
                    || NaiveDate::parse_from_str(d, "%Y-%m-%d")
                        .is_ok_and(|date| date.year() == self.year)
            })
            && (row["year"].is_null() || row["year"] == self.year || row["year"] == year)
    }
}
