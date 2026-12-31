use crate::{Cue, Work};
pub const STEP: i64 = 300_000;
pub const CONTEXT: i64 = 5_000;
pub fn check_size(bytes: usize, lines: usize) -> Work<()> {
    if bytes > 4 * 1024 * 1024 || lines > 10000 {
        return Err("转写字幕过大");
    }
    Ok(())
}
pub fn finish(mut cues: Vec<Cue>) -> Work<Vec<Cue>> {
    cues.sort_by_key(|c| c.start);
    if cues.is_empty() {
        return Err("字幕为空");
    }
    Ok(cues)
}
#[derive(Clone, Copy)]
pub struct Segment {
    start: i64,
    end: i64,
    total: i64,
}

impl Segment {
    pub fn new(start: i64, total: i64) -> Self {
        Self {
            start,
            end: (start + STEP).min(total),
            total,
        }
    }

    pub fn offset(self) -> i64 {
        (self.start - CONTEXT).max(0)
    }

    pub fn length(self) -> i64 {
        (self.end + CONTEXT).min(self.total) - self.offset()
    }

    pub fn percent(self, local: u8) -> i64 {
        let position = self.offset() + self.length() * i64::from(local) / 100;
        100 * position.clamp(self.start, self.end) / self.total
    }

    pub fn parse(self, data: &[u8]) -> Work<Vec<Cue>> {
        self.decode(data, false)
    }

    /// Whisper can extend the last cue into its padded tail. Only local
    /// recognition may trim this cue to the supplied audio duration.
    pub fn parse_whisper(self, data: &[u8]) -> Work<Vec<Cue>> {
        self.decode(data, true)
    }

    fn decode(self, data: &[u8], whisper: bool) -> Work<Vec<Cue>> {
        // Silence is valid inside a recording, but never publish an empty track.
        if data.iter().all(u8::is_ascii_whitespace) {
            return Ok(Vec::new());
        }
        let mut cues = crate::parse(data)?;
        if whisper {
            let end = self.length();
            let last = cues.last_mut().ok_or("转写片段时间超出范围")?;
            if last.start >= end || last.end > end + CONTEXT {
                return Err("转写片段时间超出范围");
            }
            last.end = last.end.min(end);
        }
        if !crate::timing::within(&cues, self.length() as f64 / 1000., 0) {
            return Err("转写片段时间超出范围");
        }
        Ok(cues)
    }

    pub fn append(self, out: &mut Vec<Cue>, cues: Vec<Cue>) {
        for mut cue in cues {
            cue.start += self.offset();
            cue.end += self.offset();
            // Assign a crossing line to exactly one core, keeping its full duration.
            let middle = (cue.start + cue.end) / 2;
            if middle < self.start || (self.end < self.total && middle >= self.end) {
                continue;
            }
            if let Some(prev) = out.last_mut()
                && prev.end > cue.start
                && prev.text.trim() == cue.text.trim()
            {
                prev.end = prev.end.max(cue.end);
                continue;
            }
            out.push(cue);
        }
    }
}

#[cfg(test)]
#[path = "../../tests/core/transcription.rs"]
mod tests;
