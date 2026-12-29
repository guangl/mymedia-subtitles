//! Query only the public title, year and (for a series) one exact episode.
//! An archive entry is not a fingerprint match. Language and audio timing are
//! still checked by the common subtitle resolver before publication.
use self::{http::Access, identity::Release};
use super::{Job, Prefetch, Storage};
use crate::archive::{self as files, BAD, Candidate, MAX_DOWNLOADS, Track};
use crate::language;
use crate::providers::UNAVAILABLE;
use crate::{Cue, Work};
pub use identity::Metadata;
use std::collections::VecDeque;

mod http;
mod identity;
#[cfg(test)]
#[path = "../../../../tests/core/discovery/archive/tests.rs"]
mod tests;

const MAX_ITEMS: usize = 2;
pub struct Search {
    access: Access,
    release: Release,
    guard: String,
    items: VecDeque<String>,
    tracks: VecDeque<Track>,
    remaining: usize,
    allow_foreign: bool,
}

fn public(t: &impl Job) -> bool {
    !t.review() && !t.private_media()
}

impl Search {
    // Only the winning track carries a guard into translation and publication.
    // A rejected download must not constrain a later local transcription.
    pub fn select(&self, task: &impl Job) {
        task.select(self.guard.clone());
    }

    pub(crate) async fn lookup<T: Job>(
        t: &T,
        metadata: Metadata,
        allow_foreign: bool,
    ) -> Work<Option<Self>> {
        if !public(t) || language::tag(t.language()).is_empty() {
            return Ok(None);
        }
        let Some(release) = Release::new(&metadata) else {
            return Ok(None);
        };
        let mut access = Access::new(T::Storage::pacing())?;
        let reply = access.json(t, release.query(), 128 * 1024).await?;
        let items = release.items(&reply);
        Ok((!items.is_empty()).then_some(Self {
            access,
            release,
            guard: metadata.guard,
            items,
            tracks: VecDeque::new(),
            remaining: MAX_DOWNLOADS,
            allow_foreign,
        }))
    }

    pub async fn next(&mut self, t: &impl Job) -> Option<Work<(Candidate, Vec<Cue>)>> {
        if self.remaining == 0 {
            return None;
        }
        // Try a native track before looking for more items. If only foreign
        // tracks are available, prefer a native one from the next edition.
        while self
            .tracks
            .front()
            .is_none_or(|track| !track.candidate.matched)
        {
            let Some(id) = self.items.pop_front() else {
                break;
            };
            let url = files::url(&format!("/metadata/{id}"));
            match self.access.json(t, url, 2 * 1024 * 1024).await {
                Ok(item) if self.release.accepts(&item["metadata"], &id) => {
                    let tracks = files::tracks(&item, &id, t.language(), self.allow_foreign);
                    self.tracks.extend(tracks);
                    self.tracks
                        .make_contiguous()
                        .sort_by_key(|track| track.rank);
                    self.tracks.truncate(MAX_DOWNLOADS);
                }
                Err(UNAVAILABLE) => {
                    self.remaining = 0;
                    return Some(Err(UNAVAILABLE));
                }
                _ => continue,
            }
        }
        let track = self.tracks.pop_front()?;
        self.remaining -= 1;
        let bytes = self.access.get(t, track.url.clone(), track.size).await;
        if matches!(bytes, Err(UNAVAILABLE)) {
            self.remaining = 0;
        }
        Some(bytes.and_then(|bytes| track.parse(&bytes)))
    }
}

pub(super) async fn prepare<S: Storage>(
    w: &Prefetch<'_>,
    fields: &serde_json::Value,
    episode: u64,
) -> Work<&'static str> {
    let meta = Metadata {
        kind: w.kind.into(),
        provider: w.provider.into(),
        external_id: w.id.into(),
        series: fields["title"].as_str().unwrap_or_default().into(),
        original: fields["original"].as_str().unwrap_or_default().into(),
        year: fields["date"]
            .as_str()
            .and_then(|s| s.get(..4))
            .and_then(|s| s.parse().ok())
            .unwrap_or_default(),
        season: w.season as i32,
        episode: if w.kind == "movie" {
            0
        } else {
            episode.try_into().unwrap_or_default()
        },
        guard: "candidate".into(),
    };
    let Some(release) = Release::new(&meta) else {
        return Ok("等待确认年份或集号");
    };
    let access = Access::new(S::pacing())?;
    let query = release.query();
    let raw = access.early(query.clone(), 128 * 1024).await?;
    let reply = serde_json::from_slice(&raw).map_err(|_| BAD)?;
    for id in release.items(&reply) {
        let url = files::url(&format!("/metadata/{id}"));
        let info = access.early(url.clone(), 2 * 1024 * 1024).await?;
        let item: serde_json::Value = serde_json::from_slice(&info).map_err(|_| BAD)?;
        if !release.accepts(&item["metadata"], &id) {
            continue;
        }
        for track in files::tracks(&item, &id, w.language, true) {
            let file = track.url.clone();
            let bytes = access.early(file.clone(), track.size).await?;
            if track.parse(&bytes).is_err() {
                continue;
            }
            for (u, data) in [(&file, &bytes), (&url, &info), (&query, &raw)] {
                S::store(u.as_str(), data)
                    .await
                    .map_err(|_| "字幕缓存写入失败")?;
            }
            return Ok("已缓存，待校时");
        }
    }
    Ok("暂无匹配，入库后查指纹")
}
