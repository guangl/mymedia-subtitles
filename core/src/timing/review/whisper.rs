use super::Audio;
use crate::{
    Cue, captions,
    timing::{
        Alignment, japanese,
        speech::{Clip, SECONDS, Script, Word},
    },
};
use serde::Deserialize;
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Words,
    Japanese,
    Chinese,
}

#[derive(Default)]
pub struct Evidence {
    clips: Option<Vec<Clip>>,
    alternative: Option<Vec<Clip>>,
}

impl Evidence {
    pub async fn compare(
        &mut self,
        t: &impl Audio,
        cues: &[Cue],
        conflict: bool,
    ) -> Option<Alignment> {
        let script = Script::new(cues);
        if self.clips.is_none() {
            let starts = script.windows(t.duration())?;
            let (model, architecture) = t.model(false).await?;
            self.clips = Some(
                dialogue(t, starts, &model, architecture)
                    .await
                    .unwrap_or_default(),
            );
        }
        let clips = self.clips.as_deref()?;
        let mut alignment = script.compare(clips);
        // The rejected cut may have selected silent or sparse regions of the
        // correct cut. Allow one new pair per task, including failed attempts.
        if conflict && alignment == Alignment::Inconclusive && clips.len() == 2 {
            if self.alternative.is_none() {
                let starts = script.windows(t.duration())?;
                if starts == [clips[0].start, clips[1].start] {
                    return None;
                }
                let (model, architecture) = t.model(false).await?;
                self.alternative = Some(
                    dialogue(t, starts, &model, architecture)
                        .await
                        .unwrap_or_default(),
                );
            }
            alignment = script.compare(self.alternative.as_deref()?);
        }
        (alignment != Alignment::Inconclusive).then_some(alignment)
    }
}

async fn dialogue(
    t: &impl Audio,
    starts: [u32; 2],
    model: &str,
    architecture: &str,
) -> Option<Vec<Clip>> {
    let mut clips = Vec::new();
    for start in starts {
        if !t.valid() || (t.auto_fill() && !t.auto_enabled()) {
            return None;
        }
        clips.push(t.recognize(start, model, architecture, Mode::Words).await?);
    }
    Some(clips)
}

#[derive(Default)]
pub struct Japanese {
    attempted: Vec<u32>,
    clips: Vec<Clip>,
}

impl Japanese {
    // Don't let a truncated candidate exhaust the budget for later releases.
    // Keep both successful and failed starts so each clip is decoded at most once.
    pub fn additional(&self, mut starts: Vec<u32>, duration: f64) -> Vec<u32> {
        if starts.len() < 3 || f64::from(starts[starts.len() - 1] - starts[0]) < duration / 3. {
            return Vec::new();
        }
        starts.retain(|start| !self.attempted.contains(start));
        let left = japanese::REGIONS.saturating_sub(self.attempted.len());
        if starts.len() > left {
            starts.sort_by_key(|start| {
                std::cmp::Reverse(
                    self.clips
                        .iter()
                        .map(|clip| clip.start.abs_diff(*start))
                        .min(),
                )
            });
            starts.truncate(left);
        }
        starts
    }

    pub async fn verify(&mut self, t: &impl Audio, cues: &[Cue]) -> Option<Alignment> {
        let starts = self.additional(japanese::windows(cues, t.duration()), t.duration());
        if !starts.is_empty() {
            let (model, architecture) = t.model(true).await?;
            for start in starts {
                if !t.valid() || !t.auto_enabled() {
                    return None;
                }
                self.attempted.push(start);
                if let Some(clip) = t
                    .recognize(start, &model, architecture, Mode::Japanese)
                    .await
                {
                    self.clips.push(clip);
                }
            }
            self.clips.sort_by_key(|clip| clip.start);
        }
        Some(japanese::compare(cues, t.duration(), &self.clips))
    }
}

#[derive(Deserialize)]
struct Transcript {
    result: Option<Detection>,
    transcription: Vec<Segment>,
}

#[derive(Deserialize)]
struct Detection {
    language: Option<String>,
}

#[derive(Deserialize)]
struct Segment {
    tokens: Vec<Token>,
}

#[derive(Deserialize)]
struct Token {
    text: String,
    id: u32,
    p: f64,
    t_dtw: f64,
}

pub fn words(bytes: &[u8]) -> Option<Vec<Word>> {
    token_words(bytes, Mode::Words)
}

pub fn japanese_words(bytes: &[u8]) -> Option<Vec<Word>> {
    // The tokenizer can split a multibyte character between two token
    // records. Discard undecodable fragments, never infer their onset.
    token_words(String::from_utf8_lossy(bytes).as_bytes(), Mode::Japanese)
}

pub fn chinese_words(bytes: &[u8]) -> Option<Vec<Word>> {
    token_words(String::from_utf8_lossy(bytes).as_bytes(), Mode::Chinese)
}

fn token_words(bytes: &[u8], mode: Mode) -> Option<Vec<Word>> {
    if bytes.len() > 512 * 1024 {
        return None;
    }
    let report: Transcript = serde_json::from_slice(bytes).ok()?;
    // The CLI's params.language is our request ("auto"). Only result.language
    // identifies the speech actually heard in this particular sample.
    if mode == Mode::Chinese && !matches!(report.result?.language.as_deref(), Some("zh" | "yue")) {
        return None;
    }
    let mut result: Vec<Word> = Vec::new();
    for segment in report.transcription {
        let mut continuing = false;
        for token in segment.tokens {
            if token.id >= 50256 {
                continue;
            }
            if !(0. ..=f64::from(SECONDS) * 100.).contains(&token.t_dtw)
                || !(0. ..=1.).contains(&token.p)
            {
                return None;
            }
            if mode != Mode::Words {
                continuing = false;
            }
            for letter in token.text.chars() {
                if mode != Mode::Words && letter == char::REPLACEMENT_CHARACTER {
                    if result.len() >= 512 {
                        return None;
                    }
                    result.push(Word {
                        text: String::new(),
                        onset: (token.t_dtw * 10.).round() as i64,
                        confidence: 0.,
                    });
                }
                if !letter.is_alphabetic() {
                    continuing = false;
                    continue;
                }
                if !continuing {
                    if result.len() >= 512 {
                        return None;
                    }
                    result.push(Word {
                        text: String::new(),
                        onset: (token.t_dtw * 10.).round() as i64,
                        confidence: token.p,
                    });
                }
                result.last_mut()?.text.extend(letter.to_lowercase());
                continuing = true;
            }
        }
    }
    if mode == Mode::Chinese {
        for word in &mut result {
            if word.text.chars().all(|c| ('一'..='龯').contains(&c)) {
                word.text = captions::simplified(&word.text, false);
            } else {
                // Keep a gap between unrelated phrases on either side.
                word.text.clear();
                word.confidence = 0.;
            }
        }
    }
    Some(result)
}

/// Match DTW heads by vocabulary and layer counts, including renamed models.
pub fn preset(header: &[u8; 40], multilingual: bool) -> Option<&'static str> {
    let fields = header.as_chunks::<4>().0;
    let field = |i: usize| u32::from_le_bytes(fields[i]);
    if field(0) != 0x67676d6c {
        return None;
    }
    let architecture = match (field(1), field(5), field(9)) {
        (51864, 4, 4) => Some("tiny.en"),
        (51864, 6, 6) => Some("base.en"),
        (51864, 12, 12) => Some("small.en"),
        (51864, 24, 24) => Some("medium.en"),
        (51865, 4, 4) => Some("tiny"),
        (51865, 6, 6) => Some("base"),
        (51865, 12, 12) => Some("small"),
        (51865, 24, 24) => Some("medium"),
        (51866, 32, 32) => Some("large.v3"),
        (51866, 32, 4) => Some("large.v3.turbo"),
        // Large v1 and v2 share this header but require different heads.
        _ => None,
    }?;
    (!multilingual || !architecture.ends_with(".en")).then_some(architecture)
}
