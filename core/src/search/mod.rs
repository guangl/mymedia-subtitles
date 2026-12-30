//! Public candidate discovery. Caller supplies task progress and local audio verification.
use crate::{
    Cue, Work,
    discovery::{Job, archive, shooter},
    language,
    providers::{self, open},
    subtitle_text,
};
use std::{collections::VecDeque, path::Path};

pub use resolve::{Resolver, resolve};
mod private;
mod resolve;

pub struct Fingerprints {
    pub open_hash: String,
    pub shooter_hash: String,
    pub size: u64,
}

pub trait Host: Send {
    type Track: Send;
    fn remote(&self) -> bool;
    /// The host supplies a verified public identity only after fingerprint searches fail.
    fn archive_metadata(
        &mut self,
        wait: bool,
    ) -> impl Future<Output = Work<Option<archive::Metadata>>> + Send;
    fn lookup(
        &mut self,
        input: Fingerprints,
        foreign: bool,
    ) -> impl Future<Output = Work<Vec<Candidate>>> + Send;
    fn stage(&mut self, stage: &'static str) -> impl Future<Output = Work<()>> + Send;
    fn verify(
        &mut self,
        candidate: Candidate,
        by_title: bool,
    ) -> impl Future<Output = Work<Option<Self::Track>>> + Send;
    fn skip(&mut self, reason: &'static str);
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Provider {
    OpenSubtitles,
    Shooter,
    Archive,
    Remote,
}

// Without translation, a native subtitle can still be worth waiting for.
// With a verified fallback, check for native tracks without delaying it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    TargetOnly,
    IncludeForeign,
    HaveFallback,
}

pub fn enabled(setting: Option<&str>, subscribed: bool, intake: bool) -> bool {
    match setting {
        Some("1") => true,
        None => subscribed && intake,
        _ => false,
    }
}

pub fn providers(t: &impl Job, auto: bool, key: bool) -> Vec<Provider> {
    if t.private_media() || t.review() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if key {
        out.push(Provider::OpenSubtitles);
    }
    if auto && matches!(t.kind(), "movie" | "series" | "anime" | "documentary") {
        out.push(Provider::Shooter);
        out.push(Provider::Archive);
    }
    out
}

enum Search {
    OpenSubtitles(providers::OpenSubtitles),
    Shooter(shooter::Search),
    Archive(archive::Search),
    Remote(VecDeque<Candidate>),
}

pub struct Candidate {
    pub label: String,
    pub matched: bool,
    pub cues: Vec<Cue>,
    pub source: String,
}

impl Provider {
    fn stage(self) -> &'static str {
        match self {
            Self::Remote => "按影片指纹查找字幕",
            Self::OpenSubtitles => "查找 OpenSubtitles 指纹字幕",
            Self::Shooter => "按影片指纹查找射手字幕",
            Self::Archive => "按片名、年份与集号查找档案字幕",
        }
    }

    async fn search<J: Job>(
        self,
        t: &J,
        scope: Scope,
        auto: bool,
        host: &mut impl Host,
    ) -> Work<Option<Search>> {
        let foreign = scope == Scope::IncludeForeign;
        Ok(match self {
            Self::Remote => {
                let (open_hash, size) = open::fingerprint(Path::new(t.path()))
                    .await?
                    .unwrap_or_default();
                let shooter_hash = if auto {
                    shooter::hash(t).await?.unwrap_or_default()
                } else {
                    String::new()
                };
                if open_hash.is_empty() && shooter_hash.is_empty() || !t.valid() {
                    return Ok(None);
                }
                let tracks = host
                    .lookup(
                        Fingerprints {
                            open_hash,
                            shooter_hash,
                            size,
                        },
                        foreign,
                    )
                    .await?;
                Some(Search::Remote(tracks.into()))
            }
            Self::OpenSubtitles => open::search(Path::new(t.path()), t.language(), foreign)
                .await?
                .map(Search::OpenSubtitles),
            Self::Shooter => shooter::Search::new(t, foreign).await?.map(Search::Shooter),
            Self::Archive => {
                if !t.valid() || language::tag(t.language()).is_empty() {
                    return Ok(None);
                }
                let wait = t.auto_fill() && scope != Scope::HaveFallback;
                let Some(metadata) = host.archive_metadata(wait).await? else {
                    return Ok(None);
                };
                archive::Search::lookup(t, metadata, foreign)
                    .await?
                    .map(Search::Archive)
            }
        })
    }
}

impl Search {
    async fn next(&mut self, t: &impl Job) -> Option<Work<Candidate>> {
        Some(match self {
            Self::Remote(tracks) => Ok(tracks.pop_front()?),
            Self::OpenSubtitles(search) => search.next().await?.map(|(c, cues)| Candidate {
                label: c.label,
                matched: c.matched,
                cues,
                source: "OpenSubtitles 指纹匹配字幕".into(),
            }),
            Self::Shooter(search) => search.next_for(t).await?.map(|(c, cues)| Candidate {
                label: c.label.into(),
                matched: c.matched,
                cues,
                source: "射手指纹匹配字幕".into(),
            }),
            Self::Archive(search) => search.next(t).await?.map(|(c, cues)| Candidate {
                label: c.label.into(),
                matched: c.matched,
                cues,
                source: format!("档案字幕 {}", c.source),
            }),
        })
    }
}

pub fn dialogue(cues: &[Cue], label: &str) -> bool {
    subtitle_text::dialogue(cues, label, true)
}

// A title-only match cannot use the leniency allowed for a local sidecar or
// exact file hash. Skip trailers, sparse samples and single-scene transcripts.
pub fn distributed(cues: &[Cue], duration: f64) -> bool {
    if !duration.is_finite() || !(90.0..=21_600.0).contains(&duration) {
        return false;
    }
    let needed = (duration / 360.).ceil().clamp(2., 10.) as usize;
    let mut thirds = [0usize; 3];
    let mut previous = None;
    for cue in cues {
        if cue.start < 0 || cue.end <= cue.start || cue.end as f64 > duration * 1000. {
            return false;
        }
        if previous.is_some_and(|last| cue.start < last + 500)
            || !cue.text.chars().any(char::is_alphabetic)
        {
            continue;
        }
        let slot = (cue.start as f64 * 3. / (duration * 1000.)) as usize;
        thirds[slot.min(2)] += 1;
        previous = Some(cue.start);
    }
    thirds.into_iter().all(|count| count >= needed)
}

fn search_plan(t: &impl Job, auto: bool, remote: bool, peer_only: bool) -> Vec<Provider> {
    if peer_only && !remote {
        return Vec::new();
    }
    let key = std::env::var("MYMEDIA_OPENSUBTITLES_API_KEY").is_ok_and(|v| !v.trim().is_empty());
    providers(t, auto, key || remote)
}

pub async fn find<J: Job, H: Host>(
    t: &J,
    auto: bool,
    mut scope: Scope,
    host: &mut H,
) -> Work<Option<(H::Track, String)>> {
    let mut plan = search_plan(
        t,
        auto,
        host.remote(),
        cfg!(all(feature = "peer-only", not(test))),
    );
    let shooter = plan.contains(&Provider::Shooter);
    if host.remote() && !plan.is_empty() {
        plan.retain(|p| *p == Provider::Archive);
        plan.insert(0, Provider::Remote);
    }
    let mut fallback = None;
    for provider in plan {
        host.stage(provider.stage()).await?;
        let mut search = match provider.search(t, scope, shooter, host).await {
            Ok(Some(search)) => search,
            Ok(None) => continue,
            Err(reason) => {
                host.skip(reason);
                continue;
            }
        };
        loop {
            host.stage("下载字幕并核对语言和时间轴").await?;
            let candidate = match search.next(t).await {
                Some(Ok(c)) => c,
                Some(Err(reason)) => {
                    host.skip(reason);
                    continue;
                }
                None => break,
            };
            let by_title = matches!(provider, Provider::Archive);
            let matched = candidate.matched;
            if !matched && scope != Scope::IncludeForeign {
                continue;
            }
            if by_title && !distributed(&candidate.cues, t.duration()) {
                host.skip(providers::REJECTED);
                continue;
            }
            let source = candidate.source.clone();
            let Some(track) = host.verify(candidate, by_title).await? else {
                continue;
            };
            if let Search::Archive(archive) = &search {
                archive.select(t);
            }
            if matched {
                return Ok(Some((track, source)));
            }
            fallback = Some((track, format!("外语字幕下载翻译 · {source}")));
            scope = Scope::HaveFallback;
            break;
        }
    }
    Ok(fallback)
}

#[cfg(test)]
#[path = "../../../tests/core/search/tests.rs"]
mod tests;
