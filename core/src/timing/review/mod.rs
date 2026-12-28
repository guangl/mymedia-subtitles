//! Evidence, sampling and acceptance policy shared by local subtitle jobs.
use super::{Alignment, Sample, compare, confirms_zero, speech::Clip, within};
use crate::{Cue, Work, discovery::Job, language, providers, search, subtitle_text};
pub use chinese::Chinese;
use std::collections::HashSet;
pub use whisper::Mode;

mod chinese;
#[cfg(test)]
#[path = "../../../../tests/core/timing/review/tests.rs"]
mod tests;
pub mod whisper;

pub trait Audio: Job {
    fn decode(&self, start: u32, length: u32) -> impl Future<Output = Work<Vec<u8>>> + Send;
    fn no_audio(&self) -> impl Future<Output = bool> + Send;
    fn model(
        &self,
        multilingual: bool,
    ) -> impl Future<Output = Option<(String, &'static str)>> + Send;
    fn recognize(
        &self,
        start: u32,
        model: &str,
        architecture: &str,
        mode: Mode,
    ) -> impl Future<Output = Option<Clip>> + Send;
}
#[derive(Debug, Clone, Copy)]
pub struct Check {
    pub offset: i64,
    pub detail: &'static str,
}

// Embedded and transcribed cues already use the timeline of this exact file.
pub fn native(cues: &[Cue], duration: f64) -> Option<Check> {
    within(cues, duration, 0).then_some(Check {
        offset: 0,
        detail: "已核对片内时间范围",
    })
}

#[derive(Default)]
pub struct Inspector {
    samples: Vec<Sample>,
    speech: whisper::Evidence,
    japanese: whisper::Japanese,
    chinese: Chinese,
    version: String,
    rejected: bool,
    refused: HashSet<blake3::Hash>,

    conflict: bool,
}

// Compare parsed cues, so changing the BOM, line endings or sequence numbers
// cannot make a rejected subtitle look new at another provider.
fn identity(cues: &[Cue]) -> blake3::Hash {
    let mut hash = blake3::Hasher::new();
    for cue in cues {
        hash.update(&cue.start.to_le_bytes());
        hash.update(&cue.end.to_le_bytes());
        hash.update(cue.text.trim().as_bytes());
        hash.update(&[0]);
    }
    hash.finalize()
}

impl Inspector {
    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }
    pub fn sampled_version(&self) -> &str {
        &self.version
    }

    pub fn rejected(&self) -> bool {
        self.rejected
    }

    // A language label belongs to the individual source. Another station can
    // correctly identify those same cues and make them usable for translation.
    pub fn reject_candidate(&mut self) {
        self.rejected = true;
    }

    // A timing failure belongs to the cues regardless of the source label.
    fn reject_timeline(&mut self, cues: &[Cue]) {
        self.reject_candidate();
        self.refused.insert(identity(cues));
    }

    pub async fn japanese(&mut self, t: &impl Audio, cues: &[Cue]) -> Work<Option<Check>> {
        if !t.valid() || !t.auto_enabled() {
            return Err("任务已失效");
        }
        if self.refused.contains(&identity(cues)) || !within(cues, t.duration(), 0) {
            return Ok(None);
        }
        let alignment = self.japanese.verify(t, cues).await;
        if !t.valid() || !t.auto_enabled() {
            return Err("任务已失效");
        }
        if alignment != Some(Alignment::Consistent(0)) {
            self.reject_timeline(cues);
            self.conflict |= alignment == Some(Alignment::Conflict);
            return Ok(None);
        }
        Ok(Some(Check {
            offset: 0,
            detail: "已核对多段日语原声对白，时间一致",
        }))
    }

    pub async fn inspect(&mut self, t: &impl Audio, cues: &[Cue]) -> Work<Option<Check>> {
        self.compare_candidate(t, cues, None).await
    }

    pub async fn by_title(
        &mut self,
        t: &impl Audio,
        cues: &[Cue],
        label: &str,
    ) -> Work<Option<Check>> {
        self.compare_candidate(t, cues, Some(label)).await
    }

    async fn compare_candidate(
        &mut self,
        t: &impl Audio,
        cues: &[Cue],
        title_language: Option<&str>,
    ) -> Work<Option<Check>> {
        if !t.valid() || (!self.version.is_empty() && self.version != t.version()) {
            return Err("核对字幕时影片已变化");
        }
        if !self.refused.is_empty() && self.refused.contains(&identity(cues)) {
            return Ok(None);
        }
        if !within(cues, t.duration(), 0) {
            self.reject_timeline(cues);
            return Ok(None);
        }
        // At least two independent windows with three spans each are needed.
        let enough = t.duration() >= 90. && cues.len() >= 6;
        if enough && self.version.is_empty() {
            self.samples = match sample(t).await {
                // An explicitly silent film can still have valid subtitles.
                Err(_) if t.valid() && t.no_audio().await && t.valid() => Vec::new(),
                result => result?,
            };
            self.version = t.version().to_owned();
        }
        let alignment = if enough {
            compare(&self.samples, cues)
        } else {
            Alignment::Inconclusive
        };
        if t.private_media()
            && title_language.is_some()
            && !self.conflict
            && alignment == Alignment::Inconclusive
            && t.duration() > 300.
            && confirms_zero(&self.samples, cues)
            && t.valid()
            && t.auto_enabled()
        {
            return Ok(Some(Check {
                offset: 0,
                detail: "前中后三段音轨与字幕活动峰值均为零偏移",
            }));
        }
        let chinese = title_language.is_some_and(crate::language::chinese);
        let spoken = if alignment == Alignment::Inconclusive
            && enough
            && self.samples.iter().any(Sample::audible)
        {
            if chinese {
                self.chinese.verify(t, cues).await
            } else {
                self.speech.compare(t, cues, self.conflict).await
            }
        } else {
            None
        };
        if !t.valid() {
            return Err("核对字幕时影片已变化");
        }
        let evidence = spoken.unwrap_or(alignment);
        if title_language.is_some() && evidence == Alignment::Inconclusive {
            // A weak title match cannot prove a version. This is not proof
            // of an offset conflict for the same text from a stronger source.
            self.reject_candidate();
            return Ok(None);
        }
        self.conflict |= evidence == Alignment::Conflict;
        // Once different cuts have been observed, bounds alone cannot prove
        // that a replacement belongs to the video.
        let mut result = if self.conflict && evidence == Alignment::Inconclusive {
            None
        } else {
            checked(cues, t.duration(), evidence)
        };
        if spoken.is_some()
            && let Some(check) = &mut result
        {
            check.detail = if chinese {
                "已核对多段中文原声对白，时间一致"
            } else if check.offset == 0 {
                "已核对两段原声对白，未发现明显偏移"
            } else {
                "已按两段原声对白校时"
            };
        }
        if result.is_none() {
            self.reject_timeline(cues);
        }
        Ok(result)
    }
}

fn checked(cues: &[Cue], duration: f64, alignment: Alignment) -> Option<Check> {
    match alignment {
        Alignment::Conflict => None,
        Alignment::Consistent(offset) => within(cues, duration, offset).then_some(Check {
            offset,
            detail: if offset == 0 {
                "已核对多段音轨，时间一致"
            } else {
                "已按多段音轨校时"
            },
        }),
        Alignment::Inconclusive => Some(Check {
            offset: 0,
            detail: "音轨或对白证据不足，仅核对时间范围",
        }),
    }
}

// Spend at most the original five minutes of decoded audio per file. Seek to
// each third on long films and avoid duplicate seeks on shorter episodes.
async fn sample(t: &impl Audio) -> Work<Vec<Sample>> {
    let duration = t.duration() as u32;
    let length = (duration / 3).min(100);
    let mut samples = Vec::with_capacity(3);
    if duration <= 300 {
        let pcm = t.decode(0, length * 3).await?;
        for (i, bytes) in pcm.chunks(length as usize * 16000).take(3).enumerate() {
            samples.push(Sample::pcm(i as u32 * length, bytes));
        }
    } else {
        for i in [1, 3, 5] {
            if !t.valid() {
                return Err("核对字幕时影片已变化");
            }
            let start = duration * i / 6 - length / 2;
            let pcm = t.decode(start, length).await?;
            samples.push(Sample::pcm(start, &pcm));
        }
    }
    if !t.valid() {
        return Err("核对字幕时影片已变化");
    }
    Ok(samples)
}

impl Inspector {
    pub async fn validate(
        &mut self,
        t: &impl Audio,
        label: &str,
        target: bool,
        cues: &[Cue],
        by_title: bool,
    ) -> Work<Option<Check>> {
        if target && !language::matches(label, t.language()) || !search::dialogue(cues, label) {
            self.reject_candidate();
            return Ok(None);
        }
        if by_title {
            self.by_title(t, cues, label).await
        } else {
            self.inspect(t, cues).await
        }
    }
    pub fn skipped(&mut self, message: &str) {
        if message != providers::UNAVAILABLE {
            self.reject_candidate();
        }
    }
    pub fn transcription_failure(&self) -> &'static str {
        if self.rejected() {
            providers::REJECTED
        } else {
            providers::TRANSCRIPTION_FAILED
        }
    }
}
// Preflight configuration only. A failed or ambiguous translation request
// must never be retried by switching to an independently transcribed track.
pub struct Translation {
    missing: Option<&'static str>,
    skipped_foreign: bool,
}

impl Translation {
    pub fn new(missing: Option<&'static str>) -> Self {
        Self {
            missing,
            skipped_foreign: false,
        }
    }
    pub fn accepts(&mut self, matched: bool) -> bool {
        if matched || self.missing.is_none() {
            return true;
        }
        self.skipped_foreign = true;
        false
    }

    pub fn scope(&self, have_fallback: bool) -> search::Scope {
        if have_fallback {
            search::Scope::HaveFallback
        } else if self.missing.is_some() {
            search::Scope::TargetOnly
        } else {
            search::Scope::IncludeForeign
        }
    }

    pub fn transcription(&self, whisper: bool, rejected: bool) -> Work<()> {
        if whisper {
            return Ok(());
        }
        if self.skipped_foreign
            && let Some(reason) = self.missing
        {
            return Err(reason);
        }
        Err(if rejected {
            providers::REJECTED
        } else {
            providers::UNAVAILABLE
        })
    }
}

pub struct Track {
    pub cues: Vec<Cue>,
    pub check: Check,
    pub matched: bool,
}
pub trait Sources {
    fn local(
        &mut self,
        policy: &mut Translation,
    ) -> impl Future<Output = Work<Option<Track>>> + Send;
    fn discover(
        &mut self,
        local: Option<Track>,
        policy: &mut Translation,
    ) -> impl Future<Output = Work<Option<(Track, String)>>> + Send;
    fn transcribe(&mut self) -> impl Future<Output = Work<Vec<Cue>>> + Send;
    fn inspector(&self) -> &Inspector;
}

pub struct Resolution<'a> {
    pub arrival: bool,
    pub automatic: bool,
    pub model: bool,
    pub duration: f64,
    pub language: &'a str,
    pub stale: &'static str,
}
impl Resolution<'_> {
    pub async fn resolve(
        &self,
        sources: &mut impl Sources,
        mut policy: Translation,
    ) -> Work<(Track, String)> {
        // A rejected arrival cannot be counted again as independent local evidence.
        let local = if self.arrival {
            None
        } else {
            match sources.local(&mut policy).await? {
                Some(track) if track.matched => return Ok((track, "匹配本地字幕".into())),
                other => other,
            }
        };
        if let Some(result) = sources.discover(local, &mut policy).await? {
            return Ok(result);
        }
        policy.transcription(self.model, sources.inspector().rejected())?;
        let cues = match sources.transcribe().await {
            Err(reason) if self.automatic && reason != self.stale => {
                return Err(sources.inspector().transcription_failure());
            }
            result => result?,
        };
        let check = native(&cues, self.duration).ok_or(if self.automatic {
            providers::REJECTED
        } else {
            "转写字幕时间超出视频范围"
        })?;
        let matched = subtitle_text::dialogue(&cues, self.language, false);
        Ok((
            Track {
                cues,
                check,
                matched,
            },
            if matched {
                "本地转写"
            } else {
                "转写翻译"
            }
            .into(),
        ))
    }
}
impl Track {
    pub fn needs_translation(&self, private: bool, allowed: impl FnOnce() -> bool) -> Work<bool> {
        if !self.matched && private && !allowed() {
            return Err("私密库未启用台词翻译，已保留原文件");
        }
        Ok(!self.matched)
    }
    pub fn verify_language(&self, language: &str) -> Work<()> {
        if !self.matched && !subtitle_text::dialogue(&self.cues, language, true) {
            return Err("字幕与媒体库语言不符，未写入");
        }
        Ok(())
    }
}
