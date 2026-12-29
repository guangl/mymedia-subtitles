use super::{
    Decision, arriving, bitmap_matches, checked_subrip, contains_chinese, decide, failure_notice,
    identity, import_name, owned, prefer, select, stop, timing_enabled,
};
use crate::{
    parse,
    timing::review::{Track, Translation, native},
};
use serde_json::{Value, json};
const ZH: &str = "1\n00:00:01,000 --> 00:00:02,000\n今天我们一起去看天上的月亮，星星也非常漂亮。\n";
#[test]
fn distinguishes_unknown_sidecars_and_generated_replacements() {
    for (suffix, locale) in [("ZH-CN.SUP", "zh"), ("cht.sup", "zh-TW"), ("en.sup", "en")] {
        assert!(bitmap_matches(suffix, locale));
    }
    assert!(!bitmap_matches("cht.sup", "zh"));
    let bytes = ZH.as_bytes();
    assert_eq!(
        select(bytes, 5., "zh", "zh", false, true, false),
        Some(true)
    );
    assert_eq!(select(bytes, 5., "", "zh", true, true, false), Some(true));
    assert_eq!(checked_subrip(bytes, 0.5, "zh", true), None);
    assert_eq!(select(b"broken", 5., "", "zh", true, true, false), None);
    for raw in [&[255][..], "こんにちは".as_bytes(), b"abc", bytes] {
        assert_eq!(select(raw, 5., "", "zh", true, false, raw == bytes), None);
    }
    assert_eq!(
        select(
            "中文".repeat(10).as_bytes(),
            5.,
            "",
            "zh",
            true,
            false,
            false
        ),
        Some(true)
    );
    assert!(contains_chinese(ZH));
    let name = import_name(bytes, "zh", true, "srt");
    assert!(name.ends_with(".sdh.zh-Hans.srt"));
    assert!(import_name(bytes, "en", false, "ass").ends_with(".en.ass"));
    assert!(owned(&name, "zh", bytes, "ja", false, &Value::Null));
    assert!(!owned("custom", "en", bytes, "en", true, &Value::Null));
    let generated = json!({"tag":"zh","digest":blake3::hash(bytes).to_hex().as_str()});
    assert!(owned("mymedia.zh.srt", "zh", bytes, "ja", true, &generated));
    assert!(!owned(
        "mymedia.zh.srt",
        "zh",
        bytes,
        "ja",
        false,
        &generated
    ));
}
#[test]
fn selects_native_dialogue_over_a_translation_backup() {
    let cues = parse(ZH.as_bytes()).unwrap();
    let mut policy = Translation::new(Some("offline"));
    assert!(matches!(
        decide(&cues, "zh", true, &mut policy),
        Decision::Inspect(true)
    ));
    assert!(matches!(
        decide(&cues, "ja", true, &mut policy),
        Decision::Reject
    ));
    assert!(matches!(
        decide(&cues, "ja", false, &mut policy),
        Decision::Skip
    ));
    let track = |matched| Track {
        cues: cues.clone(),
        matched,
        check: native(&cues, 5.).unwrap(),
    };
    let mut backup = None;
    assert!(prefer(track(false), &mut backup).is_none());
    assert!(stop(backup.is_some(), false));
    assert!(prefer(track(true), &mut backup).is_some());
    assert!(timing_enabled("tmdb", true, true));
    assert!(arriving(true, "", false, false));
}
#[test]
fn normalizes_public_identity_and_redacts_private_failures() {
    assert!(identity(json!({})).is_none());
    assert_eq!(
        identity(
            json!({"eligible":true,"pending":true,"date":"2025-07-22","season":"01","episode":"2a"})
        ),
        Some(json!({"year":2025,"season":1,"episode":-1}))
    );
    for (y, v) in [
        ("2001", json!(2001)),
        ("bad!", Value::Null),
        ("", Value::Null),
    ] {
        let fields = identity(json!({"eligible":true,"year":y,"episode":"12345"})).unwrap();
        assert_eq!(fields["year"], v);
        assert_eq!(fields["season"], 0);
        assert_eq!(fields["episode"], -1);
    }
    assert!(failure_notice("done", "", "", "", "").is_none());
    for (provider, stage, detail, expected) in [
        (
            "av",
            "识别",
            "private",
            "番号影片\n识别 · 请在后台查看失败原因",
        ),
        ("tv", "", "", "a b\n字幕处理 · 未返回错误信息"),
        ("tv", "识别", "失败", "a b\n识别 · 失败"),
    ] {
        assert_eq!(
            failure_notice("failed", provider, "root/a\tb", stage, detail)
                .unwrap()
                .1,
            expected
        );
    }
}

#[test]
fn foreign_labels_and_disabled_timing_leave_edits_intact() {
    assert_eq!(
        select(b"raw", 1., "ja", "en", false, true, false),
        Some(false)
    );
    assert!(!owned("tag", "en", b"", "bad", true, &Value::Null));
    assert!(!owned(
        "mymedia.en.srt",
        "en",
        b"",
        "zh",
        true,
        &Value::Null
    ));
    assert!(!timing_enabled("av", true, true));
    assert!(!timing_enabled("tv", false, true));
    for (a, p, m) in [(true, "bad", false), (false, "", false), (true, "", true)] {
        assert!(!arriving(a, p, m, false));
    }
    assert!(!stop(false, false));
}
