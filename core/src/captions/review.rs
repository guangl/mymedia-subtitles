use std::collections::HashSet;

pub fn review_frames(duration: f64) -> usize {
    if duration >= 180.0 { 36 } else { 6 }
}

// Require changing dialogue, not just Han characters shared with Japanese.
// Keep four-character fragments in memory only for this review.
#[derive(Default)]
struct Dialogue {
    fragments: HashSet<[char; 4]>,
    times: Vec<f64>,
}

impl Dialogue {
    fn observe(&mut self, text: &str) -> bool {
        const MARKERS: &str = "你妳我他她们們这這哪么麼吗嗎吧呢啊没沒让讓还還说說怎谁誰";
        const WORDS: &[&str] = &[
            "觉得", "覺得", "就是", "不是", "可以", "那個", "那个", "的话", "的話", "真的", "实在",
            "實在", "不要", "已经", "已經", "毕竟", "畢竟", "一起", "到底", "居然",
        ];
        const COMMON: &str = "的了是不就要也很都在有去来來能太会會给給把个個好可真到看吃";
        for line in text.lines() {
            let han: String = line.chars().filter(|c| ('一'..='鿿').contains(c)).collect();
            if !(5..=32).contains(&han.chars().count())
                || line.chars().any(|c| {
                    ('ぁ'..='ヿ').contains(&c) || c.is_ascii_alphabetic() || "|/[]()".contains(c)
                })
                || (!han.contains(|c| MARKERS.contains(c))
                    && !WORDS.iter().any(|word| han.contains(word)))
                || han
                    .chars()
                    .filter(|c| MARKERS.contains(*c) || COMMON.contains(*c))
                    .count()
                    < 2
            {
                continue;
            }
            // Ignore repeated overlays even if OCR changes a prefix or suffix.
            let chars: Vec<_> = han.chars().collect();
            if chars.iter().all(|c| *c == chars[0])
                || chars
                    .array_windows::<4>()
                    .any(|w| self.fragments.contains(w))
            {
                continue;
            }
            self.fragments.extend(chars.array_windows::<4>().copied());
            return true;
        }
        false
    }

    fn confirm(&mut self, text: &str, time: f64, duration: f64) -> bool {
        // Remember all lines in a caption block, even in an already confirmed
        // section. A repeated multi-line overlay must not vote once per line.
        let mut fresh = false;
        for line in text.lines().take(12) {
            fresh |= self.observe(line);
        }
        let third = |at: f64| (at * 3. / duration) as usize;
        if fresh
            && (review_frames(duration) == 6
                || !self.times.iter().any(|at| third(*at) == third(time)))
        {
            self.times.push(time);
        }
        self.times.len() == 3
    }
}

fn sample_time(duration: f64, frame: usize) -> f64 {
    let slot = (frame - 1) % 6;
    // The original six timestamps and offsets are unchanged. Long videos
    // visit each third first so clear dialogue can still finish in three frames.
    let position = if review_frames(duration) > 6 {
        [1, 3, 5, 2, 4, 6][slot]
    } else {
        slot + 1
    };
    let offset = [0., 0.5, -0.25, 0.25, -0.125, 0.375][(frame - 1) / 6];
    duration * (position as f64 + offset) / 7.
}

fn frame_filter(i: usize, limit: usize) -> &'static str {
    // Stack luminance and a red-ink mask for coloured text on light backgrounds.
    // Even a short clip needs three wide samples to confirm three distinct lines.
    if i <= limit - (limit / 3).max(3) {
        concat!(
            "crop=iw*0.78:ih*0.095:iw*0.11:ih*0.89,scale=1280:180:force_original_aspect_ratio=decrease,",
            "format=yuv444p,split[a][b];[a]extractplanes=y[y];",
            "[b]extractplanes=v,lut=y='if(gt(val,162),0,255)'[v];[y][v]vstack"
        )
    } else {
        "crop=iw:ih/4:0:ih-oh,scale=1280:400:force_original_aspect_ratio=decrease,format=gray"
    }
}

pub struct Review {
    duration: f64,
    dialogue: Dialogue,
    hits: Vec<f64>,
}

pub struct Sample {
    pub number: usize,
    pub time: f64,
    pub filter: &'static str,
}

impl Review {
    pub fn new(duration: f64) -> Self {
        Self {
            duration,
            dialogue: Dialogue::default(),
            hits: Vec::new(),
        }
    }

    /// Start with a narrow crop and widen the region for raised or bilingual captions.
    pub fn samples(&self) -> impl Iterator<Item = Sample> + use<> {
        let duration = self.duration;
        let limit = review_frames(duration);
        (1..=limit).map(move |i| Sample {
            number: i,
            time: sample_time(duration, i),
            filter: frame_filter(i, limit),
        })
    }

    pub fn record(&mut self, sample: &Sample, text: &str) -> Option<String> {
        if self.dialogue.confirm(text, sample.time, self.duration) {
            let finding = if review_frames(self.duration) > 6 {
                "前、中、后三段均识别到不同的中文对白"
            } else {
                "识别到 3 处不同的中文对白"
            };
            return Some(format!(
                "抽样 {} 帧，{finding} · {}",
                sample.number,
                times(&mut self.dialogue.times)
            ));
        }
        if text
            .chars()
            .filter(|ch| ('\u{3400}'..='\u{9fff}').contains(ch))
            .count()
            >= 3
        {
            self.hits.push(sample.time);
        }
        None
    }

    pub fn inconclusive(mut self) -> String {
        let limit = review_frames(self.duration);
        if self.hits.is_empty() {
            format!("抽样 {limit} 帧，未检出中文硬字幕")
        } else {
            let reason = if limit > 6 {
                "未能在前、中、后三段都确认不同的中文对白"
            } else {
                "未识别到足够的中文对白"
            };
            format!(
                "抽样 {limit} 帧，存在疑似汉字，{reason} · {}",
                times(&mut self.hits)
            )
        }
    }
}

fn times(values: &mut [f64]) -> String {
    values.sort_unstable_by(f64::total_cmp);
    values
        .iter()
        .map(|time| format!("{time:.1} 秒"))
        .collect::<Vec<_>>()
        .join("、")
}

#[cfg(test)]
#[path = "../../../tests/core/captions/review.rs"]
mod tests;
