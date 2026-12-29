use super::{matches, readiness, tag};
use serde_json::json;
#[test]
fn distinguishes_locale_scripts_bilingual_labels_and_ambiguous_hi() {
    for (input, want) in [
        ("ZH_hant_TW", "zh-Hant"),
        ("zh-hans", "zh"),
        ("zh-hk", "zh-Hant"),
        ("zh-1234", ""),
        ("en-1a", ""),
        ("en-usa", ""),
        ("zh-cn-tw", ""),
        ("zh-cn-hant", ""),
        ("zh-hans-hant", ""),
        ("EN_us", "en"),
    ] {
        assert_eq!(tag(input), want, "{input}");
    }
    for (input, target, want) in [
        ("en", "bad", false),
        ("繁體", "zh", true),
        ("Unknown", "zh", false),
        ("中英", "en", true),
        ("繁日", "ja", true),
        ("eng", "en", true),
        ("IT", "it", true),
        ("it_IT", "it", true),
        ("it (2017)", "it", false),
        ("x.it.srt", "it", true),
        ("hi.foo.srt", "hi", false),
        ("en.hi.srt", "hi", false),
        ("movie.hi.srt", "hi", true),
        ("film hi", "hi", false),
        ("it.srt", "it", true),
    ] {
        assert_eq!(matches(input, target), want, "{input}");
    }
}
#[test]
fn readiness_keeps_retry_and_translation_independent() {
    for (locale, target, review, zh, side, ok) in [
        ("en", Some("en"), "", false, false, true),
        ("en", None, "hard", true, true, false),
        ("zh", Some("fr"), "hard", false, false, true),
        ("zh", Some("fr"), "", true, true, false),
        ("zh", None, "", true, false, true),
        ("zh", None, "", false, true, true),
        ("zh", None, "", false, false, false),
    ] {
        for n in 0..5 {
            let mut v = json!({"language":locale,"subtitle_target":target,"caption_review":review,"chinese":if zh{"yes"}else{"no"},"sidecar":if side{"yes"}else{"no"},"subtitles":if n==0{"done"}else{"queued"},"auto_fill":n!=1,"review":n==2,"waiting":n!=3,"stage":(["翻译","校对","","",""][n]),"detail":if n==2{"翻译"}else{""}});
            readiness(&mut v);
            assert_eq!(v["target"], ok);
            assert_eq!(v["translating"], n < 3);
            assert_eq!(v["subtitles"] == "retrying", n == 4);
        }
    }
    assert!(crate::captions::legacy_embedded("zh", true, false));
    assert!(!crate::captions::legacy_embedded("zh", false, false));
    assert!(!crate::captions::legacy_embedded("zh", true, true));
}
