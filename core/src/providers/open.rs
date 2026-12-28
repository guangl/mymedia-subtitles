use super::{AGENT, Sources, UNAVAILABLE, body, setting};
use crate::{
    Cue, Work,
    opensubtitles::{Candidate, candidates, trusted},
    parse,
};
use reqwest::{Response, Url};
use serde_json::{Value, json};
use std::{
    io::SeekFrom,
    path::Path,
    time::{Duration, Instant},
    vec::IntoIter,
};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncSeekExt},
    time::timeout,
};

const API: &str = "https://api.opensubtitles.com/api/v1";
const BAD: &str = "OpenSubtitles 请求失败或返回无效";

// Reserve download credits lazily. A validated track never spends the others.
pub struct OpenSubtitles {
    pub(super) sources: Sources,
    key: String,
    choices: IntoIter<Candidate>,
    remaining: Duration,
}

async fn response_bytes(response: Response) -> Work<Vec<u8>> {
    if response.status().is_server_error()
        || matches!(response.status().as_u16(), 401 | 403 | 406 | 408 | 429)
    {
        return Err(UNAVAILABLE);
    }
    body(response).await
}

impl Sources {
    pub async fn opensubtitles(
        self,
        key: String,
        hash: String,
        size: u64,
        locale: &str,
        allow_foreign: bool,
    ) -> Work<OpenSubtitles> {
        let request = self
            .http
            .get(format!("{API}/subtitles"))
            .header("Api-Key", &key)
            .header("User-Agent", AGENT)
            .query(&[("moviebytesize", size.to_string()), ("moviehash", hash)])
            .timeout(Duration::from_secs(12));
        let response = self.send(request).await?;
        let reply: Value =
            serde_json::from_slice(&response_bytes(response).await?).map_err(|_| BAD)?;
        Ok(OpenSubtitles {
            sources: self,
            key,
            choices: candidates(&reply, locale, allow_foreign).into_iter(),
            remaining: Duration::from_secs(30),
        })
    }
}

impl OpenSubtitles {
    pub async fn next(&mut self) -> Option<Work<(Candidate, Vec<Cue>)>> {
        if self.remaining.is_zero() {
            return None;
        }
        let choice = self.choices.next()?;
        let start = Instant::now();
        let result = timeout(
            self.remaining,
            download(&self.sources, &self.key, choice.id),
        )
        .await
        .unwrap_or(Err(UNAVAILABLE))
        .and_then(|bytes| parse(&bytes));
        // Never retry an ambiguous ticket POST or keep spending a refused quota.
        self.remaining = if matches!(result, Err(UNAVAILABLE)) {
            Duration::ZERO
        } else {
            self.remaining.saturating_sub(start.elapsed())
        };
        Some(result.map(|cues| (choice, cues)))
    }
}

async fn download(sources: &Sources, key: &str, id: u64) -> Work<Vec<u8>> {
    let req = sources
        .http
        .post(format!("{API}/download"))
        .header("Api-Key", key)
        .header("User-Agent", AGENT)
        .json(&json!({"file_id":id,"sub_format":"srt"}))
        .timeout(Duration::from_secs(12));
    let response = sources.send(req).await?;
    let reply: Value = serde_json::from_slice(&response_bytes(response).await?).map_err(|_| BAD)?;
    let link = Url::parse(reply["link"].as_str().ok_or(BAD)?).map_err(|_| BAD)?;
    if !trusted(&link) {
        return Err(BAD);
    }
    // The file host receives no API key. Redirects are disabled on this client.
    let req = sources
        .http
        .get(link)
        .timeout(Duration::from_secs(12))
        .header("User-Agent", AGENT);
    let response = sources.send(req).await.map_err(|_| BAD)?;
    if response.status().as_u16() == 429 {
        return Err(UNAVAILABLE);
    }
    body(response).await
}

const BLOCK: usize = 65536;

pub async fn fingerprint(path: &Path) -> Work<Option<(String, u64)>> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .await
        .map_err(|_| BAD)?;
    let meta = file.metadata().await.map_err(|_| BAD)?;
    let size = meta.len();
    if !meta.is_file() || size < 2 * BLOCK as u64 {
        return Ok(None);
    }
    let mut sum = size;
    let mut buf = vec![0; BLOCK];
    for pos in [0, size - BLOCK as u64] {
        file.seek(SeekFrom::Start(pos)).await.map_err(|_| BAD)?;
        file.read_exact(&mut buf).await.map_err(|_| BAD)?;
        for word in buf.as_chunks::<8>().0 {
            sum = sum.wrapping_add(u64::from_le_bytes(*word));
        }
    }
    Ok(Some((format!("{sum:016x}"), size)))
}

pub async fn search(path: &Path, locale: &str, allow_foreign: bool) -> Work<Option<OpenSubtitles>> {
    let Some(key) = setting("MYMEDIA_OPENSUBTITLES_API_KEY") else {
        return Ok(None);
    };
    let Some((hash, size)) = fingerprint(path).await? else {
        return Ok(None);
    };
    Sources::new()?
        .opensubtitles(key, hash, size, locale, allow_foreign)
        .await
        .map(Some)
}
