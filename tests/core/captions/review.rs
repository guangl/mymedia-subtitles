use super::Review;
use super::{Dialogue, review_frames, sample_time};

#[test]
fn long_reviews_sample_each_third_first_without_changing_the_frame_budget() {
    let lines = ["你今天怎么来了", "我們明天再見吧", "这到底是怎么回事"];
    for duration in [14., 179.9, 180., 3600.] {
        let mut times = (1..=review_frames(duration))
            .map(|frame| sample_time(duration, frame))
            .collect::<Vec<_>>();
        if duration < 180. {
            assert_eq!(times.len(), 6);
            for (i, time) in times.iter().enumerate() {
                assert_eq!(*time, duration * (i + 1) as f64 / 7.);
            }
        } else {
            assert_eq!(times.len(), 36);
            for (i, time) in times.iter().take(3).enumerate() {
                assert_eq!((time * 3. / duration) as usize, i);
            }
        }
        let mut dialogue = Dialogue::default();
        for (i, line) in lines.iter().enumerate() {
            assert_eq!(dialogue.confirm(line, times[i], duration), i == 2);
        }
        times.sort_unstable_by(f64::total_cmp);
        assert!(times.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(times[0] > 0. && *times.last().unwrap() < duration);
    }
}

#[test]
fn a_localised_insert_or_repeated_overlay_cannot_confirm_a_long_film() {
    let mut dialogue = Dialogue::default();
    let overlay = "你今天怎么来了\n我們明天再見吧\n这到底是怎么回事";
    for time in [20., 150., 240.] {
        assert!(!dialogue.confirm(overlay, time, 300.));
    }
    assert!(!dialogue.confirm("大家一起吃飯吧", 30., 300.));
    assert!(!dialogue.confirm("一切都在我的计划中", 80., 300.));
    assert!(!dialogue.confirm("大家一起吃飯吧", 260., 300.));
    assert!(!dialogue.confirm("我也想知道啊", 200., 300.));
    assert!(dialogue.confirm("今天是誰的生日？", 100., 300.));
}

#[test]
fn distinguishes_changing_dialogue_from_titles_and_repeated_overlays() {
    let mut dialogue = Dialogue::default();
    for text in [
        "東京放送制作委員会",
        "君のことが好きです",
        "我的青春物語です",
        "我知道",
        "ABC你是不是也来了",
        "区此吧都選經晚人(圖全",
        "我我我我我我我",
    ] {
        assert!(!dialogue.observe(text));
    }
    assert!(dialogue.observe("但 这 种 类 型 很 难 找 吧\n我也想知道啊"));
    assert!(!dialogue.observe("这种类型很难找吧"));
    assert!(dialogue.observe("我們明天再見吧"));
    assert!(dialogue.observe("我也想知道啊"));
}

#[test]
fn accepts_conversational_questions_and_invitations() {
    let mut dialogue = Dialogue::default();
    assert!(!dialogue.observe("你昨日曾經"));
    assert!(dialogue.observe("明天一起去看海"));
    assert!(dialogue.observe("今天是誰的生日？"));
    assert!(dialogue.observe("大家一起吃飯吧"));
    assert!(dialogue.observe("一切都在我的计划中"));
}

#[test]
fn review_reports_confirmed_partial_and_missing_ocr_evidence() {
    for duration in [100., 3600.] {
        let mut review = Review::new(duration);
        let mut suspect = Review::new(duration);
        let samples = review.samples().collect::<Vec<_>>();
        assert!(samples[0].filter.contains("vstack"));
        assert!(samples.last().unwrap().filter.contains("format=gray"));
        assert!(review.record(&samples[0], "你今天怎么来了").is_none());
        assert!(review.record(&samples[1], "我們明天再見吧").is_none());
        let detail = review.record(&samples[2], "这到底是怎么回事").unwrap();
        assert!(detail.contains("抽样 3 帧"));
        assert!(suspect.record(&samples[0], "東京").is_none());
        assert!(suspect.record(&samples[1], "東京放送制作委員会").is_none());
        assert!(suspect.inconclusive().contains("疑似汉字"));
        assert!(
            Review::new(duration)
                .inconclusive()
                .contains("未检出中文硬字幕")
        );
    }
}
