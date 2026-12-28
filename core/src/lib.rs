use std::fmt::Write;

#[cfg(feature = "sources")]
pub mod archive;
#[cfg(feature = "sources")]
pub mod captions;
#[cfg(feature = "sources")]
pub mod discovery;
pub mod eligibility;
#[cfg(feature = "sources")]
pub mod intake;
#[cfg(feature = "sources")]
pub mod language;
#[cfg(feature = "sources")]
pub mod opensubtitles;
#[cfg(feature = "sources")]
pub mod providers;
#[cfg(feature = "sources")]
pub mod search;
#[cfg(feature = "sources")]
pub mod shooter;
#[cfg(feature = "sources")]
pub mod subtitle_text;
#[cfg(feature = "sources")]
pub mod subtitlecat;
pub mod timing;
pub mod transcription;

pub type Work<T> = Result<T, &'static str>;
#[derive(Clone)]
pub struct Cue {
    pub start: i64,
    pub end: i64,
    pub text: String,
}

fn timestamp(s: &str) -> Option<i64> {
    let (h, rest) = s.split_once(':')?;
    let (m, rest) = rest.split_once(':')?;
    let (sec, ms) = rest.split_once([',', '.'])?;
    if ms.len() != 3
        || ![h, m, sec, ms]
            .iter()
            .all(|s| s.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let h = h.parse::<i64>().ok()?;
    let m = m.parse::<i64>().ok()?;
    let sec = sec.parse::<i64>().ok()?;
    let ms = ms.parse::<i64>().ok()?;
    (h <= 24 && m < 60 && sec < 60).then(|| (((h * 60 + m) * 60 + sec) * 1000) + ms)
}

fn valid_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= 4000
        && !text.contains(['\0', '\r', '\n'])
        && !text.contains("-->")
}

pub fn parse(bytes: &[u8]) -> Work<Vec<Cue>> {
    let bad = "SRT 字幕时间、顺序或内容无效";
    let raw = std::str::from_utf8(bytes)
        .map_err(|_| "需要 UTF-8 字幕")?
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n");
    let mut cues = Vec::new();
    let mut last = 0;
    for block in raw.split("\n\n").map(str::trim).filter(|s| !s.is_empty()) {
        let mut lines = block.lines();
        lines
            .next()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .ok_or(bad)?;
        let (a, b) = lines.next().and_then(|s| s.split_once("-->")).ok_or(bad)?;
        let start = timestamp(a.trim()).ok_or(bad)?;
        let end = timestamp(b.split_whitespace().next().ok_or(bad)?).ok_or(bad)?;
        let text = lines.collect::<Vec<_>>().join(" ");
        if start < last || start >= end || !valid_text(&text) || cues.len() >= 10000 {
            return Err(bad);
        }
        last = start;
        cues.push(Cue { start, end, text });
    }
    if cues.is_empty() {
        return Err("字幕为空");
    }
    Ok(cues)
}

fn clock(ms: i64) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

pub fn render(cues: &[Cue], duration: f64, offset: i64) -> Work<String> {
    if !cues.iter().any(|c| {
        c.text
            .chars()
            .any(|ch| ('\u{3400}'..='\u{9fff}').contains(&ch))
    }) {
        return Err("未检测到中文文本，已停止写入");
    }
    render_text(cues, duration, offset)
}

/// Render validated cues after the caller has checked the requested language.
pub fn render_text(cues: &[Cue], duration: f64, offset: i64) -> Work<String> {
    if cues.len() > 10000 || !cues.iter().all(|cue| valid_text(&cue.text)) {
        return Err("SRT 字幕时间、顺序或内容无效");
    }
    if !timing::within(cues, duration, offset) {
        return Err("字幕时间超出视频范围，请检查版本");
    }
    let mut result = String::new();
    for (idx, c) in cues.iter().enumerate() {
        writeln!(
            &mut result,
            "{}\n{} --> {}\n{}\n",
            idx + 1,
            clock(c.start + offset),
            clock(c.end + offset),
            c.text
        )
        .unwrap();
        if result.len() > 4 * 1024 * 1024 {
            return Err("字幕过大");
        }
    }
    Ok(result)
}

/// Verify the returned dialogue and timing before publishing a remote result.
pub fn verify_rendered(
    cues: &[Cue],
    duration: f64,
    offset: i64,
    count: u32,
    srt: &str,
) -> Work<()> {
    let invalid = "字幕服务返回的内容或时间轴不符";
    if count as usize != cues.len()
        || srt.len() > 4 * 1024 * 1024
        || !timing::within(cues, duration, offset)
    {
        return Err(invalid);
    }
    let output = parse(srt.as_bytes()).map_err(|_| invalid)?;
    if output.len() != cues.len()
        || output.iter().zip(cues).any(|(actual, source)| {
            actual.start != source.start + offset
                || actual.end != source.end + offset
                || actual.text != source.text.trim_end()
        })
    {
        return Err(invalid);
    }
    Ok(())
}

/// Estimate a single delay for callers with one short 8 kHz mono PCM clip.
pub fn align(cues: &[Cue], pcm: &[u8]) -> i64 {
    timing::Sample::pcm(0, pcm)
        .estimate(cues, 0)
        .filter(|delay| cues.first().is_some_and(|cue| cue.start >= -*delay))
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "../../tests/core/tests.rs"]
mod tests;

#[cfg(all(test, feature = "sources"))]
#[path = "../../tests/core/sources.rs"]
mod sources;
