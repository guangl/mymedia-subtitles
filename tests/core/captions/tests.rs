use super::{belongs_to_sibling, embedded, folder, foreign_track, managed_tag, partial};
use super::{chinese, localized};
use crate::language;
use serde_json::json;
use std::{collections::HashSet, path::Path};

#[test]
fn classifies_full_italian_tracks_and_preserves_bilingual_priority() {
    assert_eq!(chinese("full.ITA.srt"), "no");
    assert_eq!(chinese("it.srt"), "no");
    assert_eq!(chinese("Movie (2012).full.ita.srt"), "no");
    assert_eq!(chinese("full.ita.chs.srt"), "yes");
    assert_eq!(chinese("full.editor.srt"), "unknown");
    assert_eq!(chinese("It (2017).srt"), "unknown");
}

#[test]
fn romanian_subtitles_need_a_complete_language_label_to_be_archived() {
    for code in ["ro", "RON", "rum"] {
        assert_eq!(language::tag(code), "ro");
        assert!(language::matches(&format!("full.{code}.srt"), "ro-RO"));
        assert!(!language::matches(&format!("{code}.srt"), "ru-RU"));
        assert_eq!(chinese(&format!("{code}.srt")), "no");
        assert_eq!(chinese(&format!("full.{code}.srt")), "no");
    }
    assert_eq!(chinese("ro-RO.srt"), "no");
    assert_eq!(chinese("rum.chs.srt"), "yes");
    for suffix in [
        "notes.rum.srt",
        "rum.bak.srt",
        "full.rom.srt",
        "Rum (2010).srt",
    ] {
        assert_eq!(chinese(suffix), "unknown", "{suffix}");
    }
}

#[test]
fn script_conversion_preserves_subtitle_formatting_and_other_languages() {
    let original = "Style: 学校\r\nDialogue: 0,0:00:00.00,0:00:01.00,学校,,0,0,0,,{\\fn学校}欢迎<i>电车</i>\r\n";
    for target in ["zh-TW", "zh-HK"] {
        let expected = original.replace("欢迎<i>电车", "歡迎<i>電車");
        assert_eq!(localized(original, true, target), expected);
        assert_eq!(localized(&expected, true, target), expected);
    }
    assert_eq!(localized(original, true, "en-US"), original);
    assert_eq!(localized("歡迎來到學校", false, "zh-CN"), "欢迎来到学校");
}

#[test]
fn classifies_bilingual_and_decorated_sidecars_before_translation() {
    for suffix in [
        ".ENG.[繁體中文].ass",
        ".中日双语.jpn.srt",
        ".cmn.vtt",
        ".yue.srt",
    ] {
        assert_eq!(chinese(suffix), "yes", "{suffix}");
    }
    for suffix in [".[Eng].srt", ".(fra).forced.ass", ".deu.srt", ".SPA.vtt"] {
        assert_eq!(chinese(suffix), "no", "{suffix}");
    }
    for suffix in [".srt", ".commentary.ass", ".englishdub.srt", ".unknown.vtt"] {
        assert_eq!(chinese(suffix), "unknown", "{suffix}");
    }
}

#[test]
fn only_complete_language_and_managed_labels_are_trusted() {
    for tag in ["ro-A1", "ro-ZZZ", "zz-US"] {
        assert!(!foreign_track(tag));
    }
    assert!(partial("特效") && partial("僅字幕牌") && !partial("中文字幕"));
    let siblings = HashSet::from(["Movie.extended".to_owned()]);
    assert!(belongs_to_sibling(
        Path::new("Movie.extended.en.srt"),
        &siblings
    ));
    assert!(!belongs_to_sibling(Path::new("Movie.en.srt"), &siblings));
    assert!(folder(Path::new("字幕")));
    assert_eq!(managed_tag("import-0123456789abcdef.en.srt"), Some("en"));
    for name in [
        "unknown",
        "Movie.srt",
        "Movie.en.srt",
        "mymedia.en.ass",
        "mymedia.eng.srt",
        "mymedia.xx.srt",
        "import-abcdef.en.srt",
        "import-v123456789abcdef.en.srt",
        "import-0123456789abcdef.zh.srt",
    ] {
        assert_eq!(managed_tag(name), None, "{name}");
    }
    let tracks = json!([
        {"kind":"video","language":"zh"},
        {"kind":"subtitle","language":"zh","disposition":{"forced":1}},
        {"kind":"subtitle","language":"zh","disposition":{"comment":1}},
        {"kind":"subtitle","language":"zh","title":"仅招牌"},
        {"kind":"subtitle","language":"und","title":"日本語"}
    ]);
    assert!(!embedded(&tracks, "zh"));
    assert!(embedded(&tracks, "ja"));
}
