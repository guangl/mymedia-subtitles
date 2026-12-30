//! Only provider-relative paths and exact subtitle basenames are accepted.
use super::{Sources, UNAVAILABLE, mirrors, setting};
use crate::{Work, archive, render_text, subtitlecat};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[cfg(test)]
#[path = "../../../tests/core/providers/material.rs"]
mod tests;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Query {
    Archive(String),
    Private(String),
    Mirrors,
    Mirror(usize, String),
}

pub const BLOCKED: &str = "镜像暂时拒绝请求";

fn configured() -> Vec<super::Mirror> {
    mirrors(
        setting("MYMEDIA_SUBTITLE_MIRROR").as_deref(),
        setting("MYMEDIA_SUBTITLE_FALLBACK_MIRRORS").as_deref(),
        Duration::from_secs(20),
    )
}

impl Query {
    pub fn from_url(url: &Url) -> Option<Self> {
        let tail = match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_owned(),
        };
        match url.host_str()? {
            "archive.org" => Some(Self::Archive(tail)),
            "www.subtitlecat.com" => Some(Self::Private(tail)),
            _ => None,
        }
    }

    pub async fn load(self) -> Work<Option<Vec<u8>>> {
        let timeout = Duration::from_secs(12);
        match self {
            Self::Archive(path) => {
                let url = relative("https://archive.org", &path)?;
                if !(url.path() == "/advancedsearch.php"
                    || url.path().starts_with("/metadata/")
                    || url.path().starts_with("/download/") && url.path().ends_with(".srt"))
                {
                    return Err(archive::BAD);
                }
                Sources::new()?
                    .archive(url, 4 * 1024 * 1024, || true)
                    .await
                    .map(Some)
            }
            Self::Private(path) => {
                let url = relative(subtitlecat::ORIGIN, &path)?;
                if url.path() != "/index.php" && subtitlecat::source_url(url.as_str()).is_none() {
                    return Err(UNAVAILABLE);
                }
                Sources::new()?.subtitlecat(url, timeout).await.map(Some)
            }
            Self::Mirrors => Ok(Some(vec![configured().len() as u8])),
            Self::Mirror(index, name) => {
                if name.len() > 512
                    || !name.ends_with(".srt")
                    || name.contains(['/', '\\'])
                    || name.chars().any(char::is_control)
                {
                    return Err(UNAVAILABLE);
                }
                let mut mirrors = configured();
                let mirror = mirrors.get_mut(index).ok_or(BLOCKED)?;
                match mirror.read(&name).await {
                    Ok(Some(cues)) => render_text(&cues, 86400., 0).map(|s| Some(s.into_bytes())),
                    Err(_) if !mirror.available() => Err(BLOCKED),
                    Err(_) => Err(UNAVAILABLE),
                    Ok(None) => Ok(None),
                }
            }
        }
    }
}

fn relative(origin: &str, path: &str) -> Work<Url> {
    if !path.starts_with('/')
        || path.starts_with("//")
        || path.contains(['\\', '#'])
        || path.len() > 8192
    {
        return Err(UNAVAILABLE);
    }
    let url = Url::parse(&format!("{origin}{path}")).or(Err(UNAVAILABLE))?;
    if url.origin().ascii_serialization() != origin {
        return Err(UNAVAILABLE);
    }
    Ok(url)
}
