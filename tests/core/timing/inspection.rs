use super::{
    CHINESE_DURATION, JAPANESE_DURATION, chinese_dialogue, cue, japanese_dialogue, phrases,
    recognized, sound,
};
use crate::{
    Cue, Work,
    discovery::{Job, job::Task},
    providers,
    timing::{
        Alignment,
        review::{
            Audio, Inspector, Mode, Resolution, Sources, Track, Translation, native, whisper,
        },
        speech::Clip,
    },
};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(in crate::timing) struct Film {
    duration: f64,
    private: bool,
    review: bool,
    auto: bool,
    silent: bool,
    broken: bool,
    model: bool,
    valid: AtomicUsize,
    enabled: AtomicUsize,
    shift: i64,
    empty: bool,
    quiet: bool,
    version: &'static str,
    missing: bool,
    peaks: bool,
}
fn tick(counter: &AtomicUsize) -> bool {
    counter
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
}
impl Film {
    pub(in crate::timing) fn new(duration: f64) -> Self {
        Self {
            duration,
            private: false,
            review: false,
            auto: true,
            silent: false,
            broken: false,
            model: true,
            valid: usize::MAX.into(),
            enabled: usize::MAX.into(),
            shift: 0,
            empty: false,
            quiet: false,
            version: "v1",
            missing: false,
            peaks: false,
        }
    }
}
impl Job for Film {
    type Storage = Task;
    fn kind(&self) -> &str {
        "movie"
    }
    fn review(&self) -> bool {
        self.review
    }
    fn private_media(&self) -> bool {
        self.private
    }
    fn path(&self) -> &str {
        "film"
    }
    fn language(&self) -> &str {
        "en"
    }
    fn duration(&self) -> f64 {
        self.duration
    }
    fn version(&self) -> &str {
        self.version
    }
    fn root(&self) -> &str {
        "/"
    }
    fn auto_fill(&self) -> bool {
        self.auto
    }
    fn valid(&self) -> bool {
        tick(&self.valid)
    }
    fn auto_enabled(&self) -> bool {
        tick(&self.enabled)
    }
    fn select(&self, _: String) {}
}
impl Audio for Film {
    async fn decode(&self, start: u32, _: u32) -> Work<Vec<u8>> {
        if self.broken {
            return Err("decode");
        }
        if self.peaks {
            return Ok(sound(&[0]));
        }
        if self.quiet {
            let mut bytes = sound(&[0]);
            for frame in bytes.as_chunks_mut::<2>().0 {
                let level = if frame[0] == 0 {
                    40
                } else {
                    50 + (start / 300) as u8
                };
                frame.copy_from_slice(&[level, 0]);
            }
            return Ok(bytes);
        }
        Ok(vec![30; 1600])
    }
    async fn no_audio(&self) -> bool {
        self.silent
    }
    async fn model(&self, _: bool) -> Option<(String, &'static str)> {
        self.model.then_some(("fixture".into(), "tiny"))
    }
    async fn recognize(&self, start: u32, _: &str, _: &str, mode: Mode) -> Option<Clip> {
        if self.missing {
            return None;
        }
        if self.empty {
            return Some(Clip {
                start,
                words: vec![],
            });
        }
        let clips = match mode {
            Mode::Words => recognized(if self.shift == 2000 {
                [0, 2000]
            } else {
                [self.shift; 2]
            })
            .into(),
            Mode::Chinese => chinese_dialogue().1,
            Mode::Japanese => japanese_dialogue().1,
        };
        clips.into_iter().find(|c| c.start == start)
    }
}
#[tokio::test]
async fn verifies_spoken_timing_with_fresh_and_reused_evidence() {
    let lines = phrases();
    for shift in [0, 1200] {
        let film = Film {
            shift,
            ..Film::new(700.)
        };
        let mut i = Inspector::default();
        let answer = i
            .validate(&film, "en", true, &lines, true)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(answer.offset, shift);
        assert_eq!(i.samples().len(), 3);
        assert_eq!(i.sampled_version(), "v1");
        assert_eq!(
            i.inspect(&film, &lines).await.unwrap().unwrap().offset,
            shift
        );
    }
    let film = Film::new(CHINESE_DURATION);
    let mut i = Inspector::default();
    let (cues, _) = chinese_dialogue();
    let check = i.by_title(&film, &cues, "zh").await.unwrap().unwrap();
    assert!(check.detail.contains("中文"));
    assert!(i.by_title(&film, &cues, "zh").await.unwrap().is_some());
    let mut zh = crate::timing::review::Chinese::default();
    assert_eq!(
        zh.verify(&film, &cues[..4]).await,
        Some(Alignment::Inconclusive)
    );
    let mut repeat = cues.clone();
    for c in &mut repeat {
        c.text = cues[0].text.clone();
    }
    assert_eq!(
        zh.verify(&film, &repeat).await,
        Some(Alignment::Inconclusive)
    );
    assert_eq!(
        zh.verify(&film, &cues).await,
        Some(Alignment::Consistent(0))
    );
    assert_eq!(
        zh.verify(&film, &cues[..4]).await,
        Some(Alignment::Inconclusive)
    );
    let mut shifted = cues.clone();
    for c in &mut shifted {
        c.start -= 4400;
        c.end -= 4400;
    }
    assert_eq!(zh.verify(&film, &shifted).await, Some(Alignment::Conflict));
    assert!(zh.verify(&film, &lines).await.is_none());
    for mut f in [
        Film {
            review: true,
            ..Film::new(CHINESE_DURATION)
        },
        Film {
            private: true,
            ..Film::new(CHINESE_DURATION)
        },
        Film::new(CHINESE_DURATION),
    ] {
        if !f.review && !f.private {
            f.valid = 0.into();
        }
        assert!(zh.verify(&f, &cues).await.is_none());
    }
}
#[tokio::test]
async fn verifies_japanese_dialogue_and_detects_cancelled_jobs() {
    let (cues, _) = japanese_dialogue();
    let film = Film::new(JAPANESE_DURATION);
    let mut i = Inspector::default();
    assert!(i.japanese(&film, &cues).await.unwrap().is_some());
    let outside = [cue(1000000, 1000010)];
    assert!(i.japanese(&film, &outside).await.unwrap().is_none());
    for _ in 0..2 {
        assert!(i.japanese(&film, &cues[..1]).await.unwrap().is_none());
    }
    for n in [0, 1, 5] {
        for valid in [false, true] {
            let mut f = Film::new(JAPANESE_DURATION);
            if valid {
                f.valid = n.into()
            } else {
                f.enabled = n.into()
            }
            assert!(Inspector::default().japanese(&f, &cues).await.is_err());
        }
    }
}
#[tokio::test]
async fn rejects_stale_jobs_and_bounds_resampling_after_conflicts() {
    let lines = phrases();
    let mut i = Inspector::default();
    let film = Film::new(700.);
    assert!(
        i.validate(&film, "zh", true, &lines, true)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        i.validate(&film, "zh", false, &lines, false)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        i.validate(&film, "en", false, &lines, false)
            .await
            .unwrap()
            .is_some()
    );
    for _ in 0..2 {
        assert!(i.inspect(&Film::new(5.), &lines).await.unwrap().is_none());
    }
    for (seconds, n) in [(700., 0), (700., 2), (700., 4), (700., 5), (200., 1)] {
        let f = Film {
            valid: n.into(),
            ..Film::new(seconds)
        };
        assert!(Inspector::default().inspect(&f, &lines).await.is_err());
    }
    for silent in [true, false] {
        let f = Film {
            broken: true,
            silent,
            ..Film::new(200.)
        };
        assert_eq!(
            Inspector::default().inspect(&f, &lines).await.is_ok(),
            silent
        );
    }
    let mut i = Inspector::default();
    let f = Film {
        private: true,
        quiet: true,
        ..Film::new(1200.)
    };
    let mut cues = super::dialogue();
    for (index, c) in cues.iter_mut().enumerate() {
        let change = ([150, 550, 950][index / 4] - i64::from(super::WINDOWS[index / 4])) * 1000;
        c.start += change;
        c.end += change;
    }
    assert!(
        i.by_title(&f, &cues, "en")
            .await
            .unwrap()
            .unwrap()
            .detail
            .contains("零偏移")
    );
    let mut e = whisper::Evidence::default();
    let empty = Film {
        empty: true,
        ..Film::new(700.)
    };
    assert_eq!(e.compare(&empty, &lines, true).await, None);
    let mut later = lines.clone();
    for c in &mut later {
        c.start += 20000;
        c.end += 20000;
    }
    for _ in 0..2 {
        assert_eq!(e.compare(&empty, &later, true).await, None);
    }
    for f in [
        Film {
            valid: 0.into(),
            ..Film::new(700.)
        },
        Film {
            enabled: 0.into(),
            ..Film::new(700.)
        },
        Film {
            auto: false,
            ..Film::new(700.)
        },
    ] {
        assert_eq!(
            whisper::Evidence::default()
                .compare(&f, &lines, true)
                .await
                .is_some(),
            !f.auto
        );
    }
}
struct Lookup {
    inspector: Inspector,
    local: Option<bool>,
    remote: bool,
    result: Work<Vec<Cue>>,
}
fn permission(allowed: bool) -> impl FnOnce() -> bool {
    move || allowed
}
fn track(matched: bool) -> Track {
    let cues = phrases();
    Track {
        check: native(&cues, 700.).unwrap(),
        matched,
        cues,
    }
}
impl Sources for Lookup {
    async fn local(&mut self, _: &mut Translation) -> Work<Option<Track>> {
        Ok(self.local.map(track))
    }
    async fn discover(
        &mut self,
        local: Option<Track>,
        _: &mut Translation,
    ) -> Work<Option<(Track, String)>> {
        assert!(!local.is_some_and(|t| t.matched));
        Ok(self.remote.then(|| (track(true), "remote".into())))
    }
    async fn transcribe(&mut self) -> Work<Vec<Cue>> {
        self.result.clone()
    }
    fn inspector(&self) -> &Inspector {
        &self.inspector
    }
}
#[tokio::test]
async fn resolves_local_remote_and_transcribed_dialogue_in_order() {
    let mut l = Lookup {
        inspector: Inspector::default(),
        local: Some(true),
        remote: false,
        result: Ok(phrases()),
    };
    let mut r = Resolution {
        automatic: true,
        model: true,
        arrival: false,
        duration: 700.,
        language: "en",
        stale: "stale",
    };
    let policy = || Translation::new(None);
    assert_eq!(r.resolve(&mut l, policy()).await.unwrap().1, "匹配本地字幕");
    l.local = Some(false);
    l.remote = true;
    assert_eq!(r.resolve(&mut l, policy()).await.unwrap().1, "remote");
    l.remote = false;
    r.arrival = true;
    assert_eq!(r.resolve(&mut l, policy()).await.unwrap().1, "本地转写");
    r.language = "zh";
    let (track, label) = r.resolve(&mut l, policy()).await.unwrap();
    assert_eq!(label, "转写翻译");
    assert!(track.needs_translation(true, permission(false)).is_err());
    assert!(track.needs_translation(true, permission(true)).unwrap());
    assert!(track.needs_translation(false, permission(false)).unwrap());
    assert!(track.verify_language("zh").is_err());
    assert!(track.verify_language("en").is_ok());
    let native = super::inspection::track(true);
    assert!(!native.needs_translation(true, permission(false)).unwrap());
    assert!(native.verify_language("zh").is_ok());
    l.inspector.skipped(providers::UNAVAILABLE);
    l.result = Err("broken");
    assert_eq!(
        r.resolve(&mut l, policy()).await.err(),
        Some(providers::TRANSCRIPTION_FAILED)
    );
    l.inspector.skipped("bad");
    assert_eq!(
        r.resolve(&mut l, policy()).await.err(),
        Some(providers::REJECTED)
    );
    l.result = Err("stale");
    assert_eq!(r.resolve(&mut l, policy()).await.err(), Some("stale"));
    r.automatic = false;
    l.result = Err("broken");
    assert_eq!(r.resolve(&mut l, policy()).await.err(), Some("broken"));
    l.result = Ok(phrases());
    r.duration = 1.;
    assert_eq!(
        r.resolve(&mut l, policy()).await.err(),
        Some("转写字幕时间超出视频范围")
    );
    r.model = false;
    assert_eq!(
        r.resolve(&mut l, policy()).await.err(),
        Some(providers::REJECTED)
    );
    let mut p = Translation::new(Some("disabled"));
    assert!(p.accepts(true));
    assert!(!p.accepts(false));
    assert!(policy().accepts(false));
    assert_eq!(p.transcription(false, false), Err("disabled"));
    assert_eq!(
        policy().transcription(false, false),
        Err(providers::UNAVAILABLE)
    );
    assert!(matches!(p.scope(true), crate::search::Scope::HaveFallback));
    assert!(matches!(p.scope(false), crate::search::Scope::TargetOnly));
    assert!(matches!(
        policy().scope(false),
        crate::search::Scope::IncludeForeign
    ));
}
#[tokio::test]
async fn rechecks_private_activity_version_and_conflicting_edits() {
    let film = Film::new(700.);
    let lines = phrases();
    let mut i = Inspector::default();
    assert!(i.inspect(&film, &lines).await.unwrap().is_some());
    assert!(
        i.inspect(
            &Film {
                version: "v2",
                ..Film::new(700.)
            },
            &lines
        )
        .await
        .is_err()
    );
    let bad = Film {
        broken: true,
        silent: true,
        valid: 3.into(),
        ..Film::new(700.)
    };
    assert!(Inspector::default().inspect(&bad, &lines).await.is_err());
    let private = Film {
        private: true,
        ..Film::new(700.)
    };
    let mut i = Inspector::default();
    assert!(i.inspect(&private, &lines[..2]).await.unwrap().is_some());
    assert!(
        i.by_title(&private, &lines[..2], "en")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        i.by_title(
            &Film {
                private: true,
                ..Film::new(70.)
            },
            &lines[..1],
            "en"
        )
        .await
        .unwrap()
        .is_none()
    );
    let mut i = Inspector::default();
    let conflict = Film {
        private: true,
        shift: 2000,
        ..Film::new(700.)
    };
    assert!(i.by_title(&conflict, &lines, "en").await.unwrap().is_none());
    assert!(i.inspect(&conflict, &lines[..1]).await.unwrap().is_none());
    assert!(
        i.by_title(&conflict, &lines[..2], "en")
            .await
            .unwrap()
            .is_none()
    );
    let mut cues = super::dialogue();
    for (index, c) in cues.iter_mut().enumerate() {
        let change = ([150, 550, 950][index / 4] - i64::from(super::WINDOWS[index / 4])) * 1000;
        c.start += change;
        c.end += change;
    }
    for (peaks, enabled, valid) in [(true, 10, 10), (false, 0, 10), (false, 10, 5)] {
        let f = Film {
            private: true,
            quiet: true,
            peaks,
            enabled: AtomicUsize::new(enabled),
            valid: AtomicUsize::new(valid),
            ..Film::new(1200.)
        };
        let result = Inspector::default().by_title(&f, &cues, "en").await;
        if peaks {
            assert_eq!(result.unwrap().unwrap().offset, 0)
        } else if valid == 5 {
            assert!(result.is_err())
        } else {
            assert!(result.unwrap().is_none())
        }
    }
    let (jp, _) = japanese_dialogue();
    assert!(
        Inspector::default()
            .japanese(
                &Film {
                    missing: true,
                    ..Film::new(JAPANESE_DURATION)
                },
                &jp
            )
            .await
            .unwrap()
            .is_none()
    );
    let (zh, _) = chinese_dialogue();
    let mut c = crate::timing::review::Chinese::default();
    assert!(
        c.verify(
            &Film {
                valid: 1.into(),
                ..Film::new(CHINESE_DURATION)
            },
            &zh
        )
        .await
        .is_none()
    );
    assert!(
        c.verify(
            &Film {
                version: "v2",
                ..Film::new(CHINESE_DURATION)
            },
            &zh
        )
        .await
        .is_none()
    );
    assert_eq!(
        c.verify(
            &Film {
                auto: false,
                missing: true,
                ..Film::new(CHINESE_DURATION)
            },
            &zh
        )
        .await,
        Some(Alignment::Inconclusive)
    );
}

#[tokio::test]
async fn extending_recognition_prioritizes_unheard_regions() {
    let mut jp = whisper::Japanese::default();
    let (cues, _) = japanese_dialogue();
    assert_eq!(
        jp.verify(&Film::new(JAPANESE_DURATION), &cues).await,
        Some(Alignment::Consistent(0))
    );
    let extra = jp.additional((1..=10).map(|i| 60 * i).collect(), 700.);
    assert_eq!(extra.len(), 6);
    assert_eq!(extra[0], 600);
}
