use super::{MAX, Mirror, Pacing, Sources, UNAVAILABLE, body, material::Query, mirrors, setting};
use crate::{Cue, Work, language, parse};
use std::sync::Arc;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{fs, io::AsyncReadExt};

pub const BUSY: &str = "翻译服务暂不可用，请检查服务健康状态和模型限流后重试";
pub const TRANSCRIPTION_FAILED: &str = "本地转写未完成，请检查音轨、whisper-cli 和模型";
pub const REJECTED: &str = "字幕格式、语言或时间轴未通过验收，已保留原件，暂无合格替代字幕";

pub async fn local(path: &Path) -> Work<Vec<u8>> {
    let bad = "无法读取字幕文件或路径异常";
    if fs::canonicalize(path).await.or(Err(bad))? != path {
        return Err(bad);
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .await
        .or(Err(bad))?;
    if !file.metadata().await.or(Err(bad))?.is_file() {
        return Err(bad);
    }
    let mut bytes = Vec::new();
    file.take(MAX as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .or(Err(bad))?;
    if bytes.len() > MAX {
        return Err("字幕过大");
    }
    Ok(bytes)
}

// Only request the exact media basename from a configured static SRT mirror.
// Do not expose a media path or let a browser request choose a server URL.
pub enum Source {
    Inbox(Option<PathBuf>),
    Mirror(Mirror),
    Peer {
        client: Arc<Sources>,
        index: usize,
        remaining: Duration,
    },
}

pub(crate) async fn job_sources(remote: bool, pacing: Arc<Pacing>) -> Vec<Source> {
    if cfg!(all(feature = "peer-only", not(test))) || (pacing.peer)().is_some() {
        return peer_sources(remote, pacing).await;
    }
    named_sources(remote)
}

async fn peer_sources(remote: bool, pacing: Arc<Pacing>) -> Vec<Source> {
    let mut out = named_sources(false);
    if remote && super::mirrors_enabled() {
        out.extend(remote_mirrors(pacing).await.unwrap_or_default());
    }
    out
}

// The host owns the budget and label order. The service only exposes slot numbers.
async fn remote_mirrors(pacing: Arc<Pacing>) -> Work<Vec<Source>> {
    let client = Arc::new(Sources::new()?.with_pacing(pacing));
    let response = client
        .material(Query::Mirrors, Duration::from_secs(3))
        .await?;
    let bytes = body(response).await?;
    let [count @ 1..=3] = bytes.as_slice() else {
        return Err(UNAVAILABLE);
    };
    Ok((0..usize::from(*count))
        .map(|index| Source::Peer {
            client: client.clone(),
            index,
            remaining: Duration::from_secs(20) / u32::from(*count),
        })
        .collect())
}

pub fn named_sources(remote: bool) -> Vec<Source> {
    let inbox = setting("MYMEDIA_SUBTITLE_INBOX").map(PathBuf::from);
    let (primary, others) = if remote {
        (
            setting("MYMEDIA_SUBTITLE_MIRROR"),
            setting("MYMEDIA_SUBTITLE_FALLBACK_MIRRORS"),
        )
    } else {
        (None, None)
    };
    sources(
        inbox,
        primary.as_deref(),
        others.as_deref(),
        Duration::from_secs(20),
    )
}

pub fn sources(
    inbox: Option<PathBuf>,
    primary: Option<&str>,
    others: Option<&str>,
    budget: Duration,
) -> Vec<Source> {
    let mut sources = Vec::with_capacity(4);
    if let Some(root) = inbox {
        sources.push(Source::Inbox(Some(root)));
    }
    sources.extend(
        mirrors(primary, others, budget)
            .into_iter()
            .map(Source::Mirror),
    );
    sources
}
impl Source {
    pub fn available(&self) -> bool {
        match self {
            Self::Peer { remaining, .. } => !remaining.is_zero(),
            Self::Inbox(dir) => dir.is_some(),
            Self::Mirror(mirror) => mirror.available(),
        }
    }

    pub fn remote(&self) -> bool {
        matches!(self, Self::Mirror(_) | Self::Peer { .. })
    }

    pub async fn read(&mut self, video: &Path, label: &str) -> Work<Option<Vec<Cue>>> {
        match self {
            Self::Inbox(dir) => {
                let Some(root) = dir else { return Ok(None) };
                let path = root.join(name(video, label)?);
                match fs::symlink_metadata(&path).await {
                    Ok(_) => Ok(Some(parse(&local(&path).await?)?)),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    _ => {
                        *dir = None;
                        Err(UNAVAILABLE)
                    }
                }
            }
            Self::Peer {
                client,
                index,
                remaining,
            } => {
                let start = Instant::now();
                let response = client
                    .material(Query::Mirror(*index, name(video, label)?), *remaining)
                    .await;
                *remaining = remaining.saturating_sub(start.elapsed());
                match response {
                    Ok(r) if r.status().as_u16() == 404 => Ok(None),
                    Ok(r) if !matches!(r.status().as_u16(), 401 | 403 | 429) => {
                        parse(&body(r).await?).map(Some)
                    }
                    _ => {
                        *remaining = Duration::ZERO;
                        Err(UNAVAILABLE)
                    }
                }
            }
            Self::Mirror(mirror) => mirror.read(&name(video, label)?).await,
        }
    }
}

fn name(video: &Path, label: &str) -> Work<String> {
    if label.is_empty()
        || !label
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-')
    {
        return Err("字幕语言无效");
    }
    let name = video
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("文件名无效")?;
    Ok(format!("{name}.{label}.srt"))
}

// Preserve the legacy zh target accepted by existing bridges. Other locales
// keep regional spelling when known, with no arbitrary library text in a prompt.
pub fn target_language(locale: &str) -> &str {
    match language::tag(locale) {
        "zh" => "zh",
        "zh-Hant" if locale.eq_ignore_ascii_case("zh-HK") => "zh-HK",
        "zh-Hant" => "zh-TW",
        tag if locale.split_once('-').is_some_and(|(base, region)| {
            base.eq_ignore_ascii_case(tag)
                && region.len() == 2
                && region.bytes().all(|c| c.is_ascii_alphabetic())
        }) =>
        {
            locale
        }
        tag => tag,
    }
}
