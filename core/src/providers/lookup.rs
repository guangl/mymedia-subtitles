//! Public fingerprint lookup, with one shared deadline and no caller-supplied URL.
use super::{Sources, UNAVAILABLE};
use crate::{
    Cue, Work,
    discovery::shooter::{Search, valid_hash},
    language, render_text, subtitle_text,
};
use std::time::Duration;
use tokio::time::timeout;

const LIMIT: usize = 3;
const INVALID: &str = "字幕指纹、语言或时长无效";

pub struct Fingerprints<'a> {
    pub open: &'a str,
    pub size: u64,
    pub shooter: &'a str,
    pub language: &'a str,
    pub allow_foreign: bool,
    pub duration: f64,
}

pub struct Track {
    pub label: String,
    pub matched: bool,
    pub srt: String,
    pub source: &'static str,
}

fn digest(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Fingerprints<'_> {
    fn validate(&self) -> Work<()> {
        if (self.open.is_empty() && self.shooter.is_empty())
            || !self.open.is_empty() && (self.size < 131072 || !digest(self.open, 16))
            || !self.shooter.is_empty() && !valid_hash(self.shooter)
            || language::tag(self.language).is_empty()
            || !(0.001..=86400.).contains(&self.duration)
        {
            return Err(INVALID);
        }
        Ok(())
    }

    pub async fn lookup(&self, key: Option<String>) -> Work<Vec<Track>> {
        self.validate()?;
        let mut first = Vec::new();
        let mut second = Vec::new();
        // Keep completed candidates even when one site exceeds the deadline.
        let result = timeout(Duration::from_secs(24), async {
            tokio::join!(
                self.open_tracks(key, &mut first),
                self.shooter_tracks(&mut second)
            )
        })
        .await;
        first.extend(second);
        if first.is_empty() {
            let (open, shooter) = result.map_err(|_| UNAVAILABLE)?;
            open.and(shooter)?;
        }
        first.sort_by_key(|candidate| !candidate.matched);
        first.truncate(LIMIT);
        Ok(first)
    }

    async fn open_tracks(&self, key: Option<String>, tracks: &mut Vec<Track>) -> Work<()> {
        let Some(key) = key.filter(|s| !self.open.is_empty() && !s.trim().is_empty()) else {
            return Ok(());
        };
        let mut search = Sources::new()?
            .opensubtitles(
                key,
                self.open.into(),
                self.size,
                self.language,
                self.allow_foreign,
            )
            .await?;
        while let Some(result) = search.next().await {
            let Ok((candidate, cues)) = result else {
                if matches!(result, Err(UNAVAILABLE)) {
                    return Err(UNAVAILABLE);
                }
                continue;
            };
            if self.add(
                tracks,
                candidate.label,
                candidate.matched,
                &cues,
                "OpenSubtitles 指纹匹配字幕",
            ) {
                // Stop spending ticket credits once a viable track is found.
                break;
            }
        }
        Ok(())
    }

    async fn shooter_tracks(&self, tracks: &mut Vec<Track>) -> Work<()> {
        if self.shooter.is_empty() {
            return Ok(());
        }
        let mut search = Search::from_hash(self.shooter.into(), self.language, self.allow_foreign)?;
        while let Some(result) = search.next(self.duration, &|| true).await {
            let (candidate, cues) = match result {
                Ok(track) => track,
                Err(UNAVAILABLE) => return Err(UNAVAILABLE),
                Err(_) => continue,
            };
            self.add(
                tracks,
                candidate.label.into(),
                candidate.matched,
                &cues,
                "射手指纹匹配字幕",
            );
            if tracks.len() == LIMIT {
                break;
            }
        }
        Ok(())
    }

    fn add(
        &self,
        tracks: &mut Vec<Track>,
        label: String,
        matched: bool,
        cues: &[Cue],
        source: &'static str,
    ) -> bool {
        if !subtitle_text::dialogue(cues, &label, true) {
            return false;
        }
        let Ok(srt) = render_text(cues, self.duration, 0) else {
            return false;
        };
        tracks.push(Track {
            label,
            matched,
            srt,
            source,
        });
        true
    }
}
