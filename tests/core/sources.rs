use crate::{
    Cue,
    archive::{BAD, mirror, tracks, url},
    language,
    opensubtitles::{candidates, trusted},
    shooter::{self, API, languages, ticket_url, tickets},
    subtitle_text,
    subtitlecat::{
        ORIGIN, candidates as editions, links, matches, pages, paired, plausible, source_url,
        translation,
    },
};
use encoding_rs::GB18030;
use md5::{Digest, Md5};
use serde_json::{Value, json};
use url::Url;

fn dialogue(lines: &[&str]) -> Vec<Cue> {
    lines
        .iter()
        .enumerate()
        .map(|(i, text)| Cue {
            start: (i as i64) * 2000,
            end: (i as i64) * 2000 + 1000,
            text: (*text).to_owned(),
        })
        .collect()
}

#[test]
fn language_checks_do_not_mistake_chinese_credits_for_translated_dialogue() {
    const ENGLISH: &str = "Our train will arrive at the station just before sunset.";
    let mut track = dialogue(&[ENGLISH; 36]);
    for cue in &mut track[..3] {
        cue.text = "本片字幕由制作小组翻译并校对".into();
    }
    for labelled in [true, false] {
        assert!(!subtitle_text::dialogue(&track, "zh-TW", labelled));
    }
    assert_eq!(subtitle_text::detected(&track), Some("en"));
    assert!(subtitle_text::dialogue(&track, "en", true));

    // Fill more than the former 16 KiB prefix. The ending still counts.
    let intro = "这是很长的片头字幕".repeat(100);
    for cue in &mut track[..24] {
        cue.text = intro.clone();
    }
    assert_ne!(subtitle_text::detected(&track), Some("zh"));
    assert!(!subtitle_text::dialogue(&track, "zh-CN", true));
}

#[test]
fn bilingual_tracks_need_script_throughout_even_when_the_first_and_last_parts_match() {
    let mut track = dialogue(&["See you soon."; 18]);
    for cue in track.iter_mut().step_by(3) {
        cue.text = "<i>我们明天见。</i> See you tomorrow.".into();
    }
    assert!(subtitle_text::dialogue(&track, "zh", true));
    assert!(subtitle_text::dialogue(&track, "zh-Hant", false));
    assert!(subtitle_text::dialogue(&track, "en-GB", true));
    assert_eq!(subtitle_text::detected(&track), Some("zh"));
    track[6].text = "See you tomorrow.".into();
    assert!(!subtitle_text::dialogue(&track, "zh", true));
    assert_ne!(subtitle_text::detected(&track), Some("zh"));
}

#[test]
fn short_labels_and_unlabelled_japanese_do_not_turn_kanji_titles_into_chinese_tracks() {
    assert!(subtitle_text::dialogue(&dialogue(&["你好！"]), "zh", true));
    assert!(subtitle_text::dialogue(&dialogue(&["Hello!"]), "en", true));
    assert!(!subtitle_text::dialogue(&[], "zh", true));
    let title = dialogue(&["東京駅周辺観光案内"]);
    assert!(!subtitle_text::dialogue(&title, "zh", false));
    assert!(!subtitle_text::dialogue(&title, "ja", true));
    assert_eq!(subtitle_text::detected(&title), None);
    let japanese = dialogue(&["明日は学校まで一緒に歩いて行きませんか。"; 8]);
    assert_eq!(subtitle_text::detected(&japanese), Some("ja"));
    assert!(subtitle_text::dialogue(&japanese, "ja", false));
    assert!(!subtitle_text::dialogue(&japanese, "zh", false));
    assert!(!subtitle_text::dialogue(&japanese, "zh", true));
}

#[test]
fn markup_or_effects_cannot_identify_a_track_but_real_dialogue_after_them_can() {
    let empty = dialogue(&[
        "[掌声]",
        "（音乐响起）",
        "【无人说话】",
        "<i>123</i>",
        "♪ … ♪",
    ]);
    assert_eq!(subtitle_text::detected(&empty), None);
    assert!(!subtitle_text::dialogue(&empty, "zh", true));
    let effects = dialogue(&[r#"{\fn字体}<font face="中文">[响声] It is time to go.</font>"#; 12]);
    assert!(!subtitle_text::dialogue(&effects, "zh", true));
    assert!(subtitle_text::dialogue(&effects, "en", true));
    let spoken = dialogue(&["（叹气）我们还是现在就去车站吧。"; 6]);
    assert!(subtitle_text::dialogue(&spoken, "zh", false));
}

#[test]
fn recognizes_library_languages_in_tracks_and_managed_filenames() {
    for (locale, tag, label) in [
        ("zh-CN", "zh", "chs"),
        ("zh-TW", "zh-Hant", "繁體中文"),
        ("zh-HK", "zh-Hant", "ZHO"),
        ("en-US", "en", "eng"),
        ("en-GB", "en", "English"),
        ("ja-JP", "ja", "JPN"),
        ("ko-KR", "ko", "kor"),
        ("fr-FR", "fr", "fre"),
        ("de-DE", "de", "ger"),
        ("es-ES", "es", "spa"),
        ("it-IT", "it", "ita"),
        ("pt-BR", "pt", "por"),
        ("ro-RO", "ro", "ron"),
        ("ru-RU", "ru", "rus"),
        ("th-TH", "th", "tha"),
        ("hi-IN", "hi", "hin"),
    ] {
        assert_eq!(language::tag(locale), tag);
        for value in [
            label.to_owned(),
            format!("mymedia.{tag}.srt"),
            format!("import-0123456789abcdef.{tag}.ass"),
            format!("track-0.{tag}.srt"),
            format!("full.{label}.vtt"),
        ] {
            assert!(language::matches(&value, locale), "{value} / {locale}");
        }
        assert!(!language::matches("unrelated.srt", locale));
    }
    assert!(language::traditional("zh-Hant-TW"));
    assert!(!language::traditional("zh-Hans"));
    assert!(language::matches("it", "it"));
    assert!(language::matches("hi-IN", "hi"));
    assert!(language::matches("电影.简英双语.srt", "zh-CN"));
    assert!(language::matches("电影.gb.srt", "zh-CN"));
    assert!(language::matches("简英双语", "en-US"));
    assert!(language::matches("繁日", "ja-JP"));
    assert!(language::matches("Movie.[eng].繁體中文.srt", "zh_CN"));
    assert!(!language::matches("English.en-GB.srt", "zh-CN"));
    assert!(!language::chinese_label("en-gb.srt"));
    assert!(!language::matches("en.hi.srt", "hi-IN"));
    assert!(!language::matches("It.unknown.srt", "it-IT"));
    assert!(!language::matches("It (2017).srt", "it-IT"));
    for unknown in [
        "",
        "und",
        "en/../test",
        "zh-../../",
        "not-a-locale",
        "xx",
        "zh-Hans-Hant",
        "zh-CN-hans",
        "zh-1234",
        "en-12",
        "en-us-us",
    ] {
        assert_eq!(language::tag(unknown), "");
        assert!(!language::matches("unknown.srt", unknown));
    }
}
fn file(name: &str, body: &[u8]) -> Value {
    let digest = u128::from_be_bytes(Md5::digest(body).into());
    json!({"name":name,"source":"original","size":body.len().to_string(),"md5":format!("{digest:032x}")})
}

#[test]
fn uses_only_safe_labeled_original_tracks_and_validates_body_and_source() {
    let bytes = b"1\n00:00:01,000 --> 00:00:02,000\nHello\n";
    let mut files = Vec::new();
    for invalid in [
        "blue_bird.abcdefghijklmn.srt",
        "blue_bird.asr.srt",
        "blue_bird.srt",
        "blue_bird-zh-hans-gb.srt",
        "blue_bird.en.srt.zip",
        "different.en.srt",
        "blue_bird-../en.srt",
        "blue_bird-en?new.srt",
        "blue_bird-zh%2Fen.srt",
    ] {
        files.push(file(invalid, bytes));
    }
    for (key, value) in [
        ("source", json!("derivative")),
        ("size", json!("4194305")),
        ("md5", json!("bad")),
        ("md5", json!("g".repeat(32))),
        ("private", json!(true)),
    ] {
        let mut row = file("blue_bird.en.srt", bytes);
        row[key] = value;
        files.push(row);
    }
    let mut data = json!({"files":files});
    assert!(tracks(&data, "blue_bird", "zh-Hant", true).is_empty());
    data["files"].as_array_mut().unwrap().extend(
        [
            "blue_bird.en.srt",
            "blue_bird-zh-hans.srt",
            "blue_bird-zh-hant.srt",
            "blue_bird-zh-hans.srt",
        ]
        .map(|name| file(name, bytes)),
    );
    for bad in ["", "_bird", "blue/bird", "blue..bird", &"a".repeat(101)] {
        assert!(tracks(&data, bad, "zh-TW", true).is_empty());
    }
    let other = tracks(&data, "blue_bird", "ja", true);
    assert_eq!(other[0].candidate.label, "en");
    assert!(other.iter().all(|track| !track.candidate.matched));
    let targets = tracks(&data, "blue_bird", "zh-TW", false);
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0].candidate.label, "zh-Hant");
    assert!(targets[1].candidate.matched);
    let mut candidates = tracks(&data, "blue_bird", "zh-CN", true);
    assert_eq!(candidates.len(), 3);
    assert_eq!(candidates[0].candidate.label, "zh");
    let english = candidates.pop().unwrap();
    assert_eq!(
        english.url.as_str(),
        "https://archive.org/download/blue_bird/blue_bird.en.srt"
    );
    let (choice, cues) = english.parse(bytes).unwrap();
    assert!(!choice.matched);
    assert_eq!(choice.source, "https://archive.org/details/blue_bird");
    assert_eq!(cues[0].text, "Hello");
    let mut corrupted = bytes.to_vec();
    corrupted[0] = b'2';
    assert!(matches!(
        candidates.pop().unwrap().parse(&corrupted),
        Err(BAD)
    ));
    assert!(matches!(
        candidates.pop().unwrap().parse(&bytes[1..]),
        Err(BAD)
    ));
}

#[test]
fn redirects_only_to_the_same_file_on_an_archive_storage_mirror() {
    let request = url("/download/bird/bird.en.srt");
    for location in [
        "https://ia800123.us.archive.org/1/items/bird/bird.en.srt",
        "https://dn123456.ca.archive.org/31/items/bird/bird.en.srt",
    ] {
        assert!(mirror(&request, location).is_some());
    }
    for location in [
        "http://ia800123.us.archive.org/1/items/bird/bird.en.srt",
        "https://ia800123.us.archive.org.invalid/1/items/bird/bird.en.srt",
        "https://ia800123.us.archive.org:8080/1/items/bird/bird.en.srt",
        "https://user@ia800123.us.archive.org/1/items/bird/bird.en.srt",
        "https://:pw@ia800123.us.archive.org/1/items/bird/bird.en.srt",
        "https://ia800123.us.archive.org/1/items/bird/bird.en.srt#x",
        "https://ia800123.us.archive.org//items/bird/bird.en.srt",
        "https://ia800123.us.archive.org/a/items/bird/bird.en.srt",
        "https://ia800123.us.archive.org/1/items/bird/bird.en.srt?token=secret",
        "https://ia800123.us.archive.org/1/items/bird/bird.zh.srt",
        "https://ia800123.us.archive.org/1/items/other/bird.en.srt",
        "https://archive.org/1/items/bird/bird.en.srt",
        "https://127.0.0.1/1/items/bird/bird.en.srt",
    ] {
        assert!(mirror(&request, location).is_none(), "{location}");
    }
}

#[test]
fn only_queries_foreign_languages_when_translation_is_available() {
    assert_eq!(languages("zh-TW", true), ["zh", "en"]);
    assert_eq!(languages("zh-CN", false), ["zh"]);
    assert_eq!(languages("en-GB", true), ["en", "zh"]);
    assert_eq!(languages("ja", true), ["en", "zh"]);
    assert!(languages("ja", false).is_empty());
    assert!(languages("und", true).is_empty());
}

fn ticket(id: u8) -> String {
    format!("{API}?fetch={id:040}%3D%3D&nonce=%00%FF0123456789abcd")
}

#[test]
fn keeps_binary_nonce_intact_and_accepts_only_exact_download_tickets() {
    let valid = ticket(1);
    assert_eq!(ticket_url(&valid).unwrap().as_str(), valid);
    for bad in [
        valid.replace("https:", "http:"),
        valid.replace("www.", "user@www."),
        valid.replace("cn/", "cn.external.test/"),
        valid.replace("cn/", "cn:443/"),
        valid.replace("/api/", "/other/../api/"),
        valid.replace("subapi.php", "auth"),
        valid.replace("fetch=", "file="),
        valid.replace("&nonce=", "&extra=a&nonce="),
        valid.replace("&nonce=", "&nonce=x&nonce="),
        valid.replace("%FF", "%GG"),
        valid.replace("%FF", ""),
        valid.replace("%FF", "xy"),
        format!("{valid}{}", "a".repeat(2048)),
        format!("{valid}#fragment"),
        format!("{valid}\n"),
    ] {
        assert!(ticket_url(&bad).is_none());
    }
}

#[test]
fn skips_unsafe_and_multi_file_rows_and_prefers_distinct_plain_subtitles() {
    assert!(tickets(&[0xff]).unwrap().is_empty());
    assert!(tickets(b"{}").is_err());
    let file = |id, ext| json!({"Link":ticket(id),"Ext":ext});
    let body = json!([
        {"Files":[file(1, "ass")],"Delay":-1500},
        {"Files":[file(2, "idx"),file(3, "srt")],"Delay":0},
        {"Files":[file(4, "srt")]},
        {"Files":[file(5, "srt")],"Delay":9_000_000_000i64},
        {"Files":[file(6, "zip")],"Delay":0},
        {"Files":[{"Link":"https://invalid.example/x","Ext":"srt"}],"Delay":0},
        {"Files":[file(7, "SRT")],"Delay":50},
        {"Files":[file(7, "srt")],"Delay":0},
        {"Files":[file(8, "SSA")],"Delay":0},
        {"Files":[file(9, "srt")],"Delay":0},
    ]);
    let choices = tickets(&serde_json::to_vec(&body).unwrap()).unwrap();
    assert_eq!(choices.len(), 3);
    assert_eq!(choices[0].url.as_str(), ticket(7));
    assert!(!choices[0].styled);
    assert_eq!(choices[0].delay, 50);
    assert_eq!(choices[1].url.as_str(), ticket(9));
    assert_eq!(choices[2].url.as_str(), ticket(1));
    assert!(choices[2].styled);
    assert_eq!(choices[2].delay, -1500);
}

#[test]
fn limits_the_origin_and_accepts_only_a_single_clean_filename() {
    for bad in [
        "//outside.invalid/subs/1/TST-001.html",
        "https://www.subtitlecat.com.evil/subs/1/test.html",
        "https://www.subtitlecat.com@outside.invalid/subs/1/test.html",
        "http://www.subtitlecat.com/subs/1/test.html",
        "/subs/1/..",
        "/subs//name",
        "/subs/1/",
        "/subs/1/a%00b",
        "subs/10/%2E%2e",
        "subs/2/a%2fb",
        "subs/5/a%5Cb",
        "/subs/3/a%252fb",
        "/subs/2/a/../b",
        "/subs/1/%09foo",
        "/subs/1/foo?bar",
        "subs/1/a#b",
        "subs/1/a%3fb",
        "subs/1/abc%ff",
        "/subs/a1/test.html",
        "/subs/1/%",
        "subs/2/%20",
    ] {
        assert!(source_url(bad).is_none(), "{bad}");
    }
    for prefix in ["", "/", &format!("{ORIGIN}/")] {
        assert_eq!(
            source_url(&format!("{prefix}subs/4/test.html"))
                .unwrap()
                .as_str(),
            format!("{ORIGIN}/subs/4/test.html")
        );
    }
}
#[test]
fn download_links_require_the_same_edition_even_when_language_folders_differ() {
    let page = source_url("/subs/100/site%40TST-001%28v1%20english%29.html").unwrap();
    let ja = r#"<a id="download_ja" href="/subs/300/site@TST-001(v1 english)-ja.srt"></a>"#;
    let zh = r#"<a id="download_zh-CN" href="/subs/500/site@TST-001(v1 english)-zh-CN.srt"></a>"#;
    // A target-only edition may be cached but must not pass as a verified pair.
    let (original, target) = editions(zh.as_bytes(), &page, "zh-CN").unwrap();
    assert!(original.is_none() && target.is_some());
    assert!(links(zh.as_bytes(), &page, "zh-CN").is_err());
    let other = zh.replace("v1", "v2");
    assert!(
        editions(other.as_bytes(), &page, "zh-CN")
            .unwrap()
            .1
            .is_none()
    );
    let good = format!("{ja}{zh}");
    assert!(links(good.as_bytes(), &page, "zh-CN").unwrap().1.is_some());
    assert!(links(good.as_bytes(), &page, "zh-TW").unwrap().1.is_none());
    assert!(links(good.as_bytes(), &page, "ja").unwrap().1.is_none());
    for wrong in [
        zh.replace("v1", "v2"),
        zh.replace("-zh-CN.srt", "-en.srt"),
        format!("{zh}{zh}"),
    ] {
        assert!(
            links(format!("{ja}{wrong}").as_bytes(), &page, "zh-CN")
                .unwrap()
                .1
                .is_none()
        );
    }
    for bad in [
        zh.to_owned(),
        format!("{ja}{ja}"),
        ja.replace("TST-001", "TST-002"),
    ] {
        assert!(links(bad.as_bytes(), &page, "zh-CN").is_err());
    }
}
#[test]
fn a_translation_cannot_inherit_evidence_from_a_different_timeline() {
    let line = |start, end| Cue {
        start,
        end,
        text: String::new(),
    };
    let source = [line(0, 1200), line(1200, 2500)];
    assert!(paired(&source, &source));
    assert!(!paired(&source, &source[1..]));
    assert!(!paired(&source, &[line(0, 1201), line(1200, 2500)]));
    assert!(!paired(&source, &[line(0, 1200), line(1201, 2500)]));
}
#[test]
fn same_timestamps_require_real_target_language_dialogue_across_the_track() {
    let track = |text: &str| -> Vec<Cue> {
        (0..90)
            .map(|n| Cue {
                start: n * 2000,
                end: n * 2000 + 1000,
                text: text.to_owned(),
            })
            .collect()
    };
    let japanese = track("今日は晴れですね。");
    let mut chinese = track("今天天气很好。");
    assert!(plausible(&japanese, "ja"));
    assert!(!plausible(&japanese[..6], "ja"));
    assert!(!translation(&japanese[..6], &chinese, "zh-CN"));
    assert!(plausible(
        &track("Our train will arrive at the station just before sunset."),
        "en"
    ));
    assert!(translation(&japanese, &chinese, "zh-CN"));
    assert!(!translation(&japanese, &japanese, "zh-CN"));
    for c in &mut chinese[30..60] {
        c.text = "A sunny day".into();
    }
    assert!(!translation(&japanese, &chinese, "zh-CN"));
    let mut sparse = track("A sunny day");
    for n in [0, 30, 60] {
        sparse[n].text = "中文字幕".into();
    }
    assert!(!translation(&japanese, &sparse, "zh-CN"));
    let same = track("東京京都観光案内");
    assert!(!translation(&same, &same, "zh-CN"));
}
fn candidate(reply: &Value, locale: &str) -> Option<(u64, bool)> {
    candidates(reply, locale, true)
        .first()
        .map(|row| (row.id, row.matched))
}

#[test]
fn ranks_exact_single_file_subtitles() {
    let item = |id, lang, exact| json!({"attributes":{"moviehash_match":exact,"language":lang,"files":[{"file_id":id}]}});
    let malformed = json!({"data":[
        {"attributes":{"moviehash_match":true}},
        {"attributes":{"moviehash_match":true,"language":"en"}},
        item(0,"en",true),
        item(2,"ro",true),
    ]});
    assert!(candidates(&malformed, "en", true).is_empty());
    let mut reply = json!({"data":[item(1,"zh",false),item(2,"en",true),item(3,"ja",true)]});
    assert_eq!(candidate(&reply, "zh-CN"), Some((3, false)));
    assert_eq!(candidate(&reply, "en-US"), Some((2, true)));
    assert_eq!(candidate(&reply, "ja-JP"), Some((3, true)));
    reply["data"][0]["attributes"]["moviehash_match"] = json!(true);
    assert_eq!(candidate(&reply, "zh-CN"), Some((1, true)));
    reply["data"][0]["attributes"]["files"] = json!([{"file_id":1},{"file_id":3}]);
    assert_eq!(candidate(&reply, "zh-CN"), Some((3, false)));
    assert!(trusted(
        &Url::parse("https://dl.opensubtitles.org/file").unwrap()
    ));
    assert!(trusted(
        &Url::parse("https://opensubtitles.org/file").unwrap()
    ));
    for link in [
        "http://dl.opensubtitles.org/file",
        "https://fakeopensubtitles.com/x",
        "https://opensubtitles.org:1234/x",
        "https://:pw@opensubtitles.org/x",
        "https://opensubtitles.com@127.0.0.1/x",
    ] {
        assert!(!trusted(&Url::parse(link).unwrap()));
    }
}

#[test]
fn shooter_decodes_legacy_text_and_preserves_dialogue_between_cue_numbers() {
    let text = concat!(
        "1\r00:00:01,000 --> 00:00:02,000\r今天是晴天。\r\rSunny today.\r\r",
        "2\r00:00:03,000 --> 00:00:04,000\r明天见。\r123\rSee you tomorrow.\r"
    );
    let utf16: Vec<_> = [0xff, 0xfe]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    let (gb, _, _) = GB18030.encode(text);
    for bytes in [utf16.as_slice(), gb.as_ref(), text.as_bytes()] {
        let decoded = shooter::decode(bytes).unwrap();
        let cues = shooter::plain(&decoded).unwrap();
        assert_eq!(cues[0].text, "今天是晴天。 Sunny today.");
        assert_eq!(cues[1].text, "明天见。 123 See you tomorrow.");
        assert!(shooter::dialogue(&cues, "zh"));
        assert!(!shooter::dialogue(&cues, "ja"));
    }
    let english = dialogue(&["This is the last train to leave the station today."; 9]);
    assert!(shooter::dialogue(&english, "en"));
    assert!(!shooter::dialogue(
        &dialogue(&["中文字幕", "ok", "ok"]),
        "zh"
    ));
    assert!(shooter::decode(b"binary\0payload").is_err());
    assert!(shooter::decode(&[0xff, 0xfe, 1]).is_err());
    assert!(shooter::decode(&vec![b'a'; 4 * 1024 * 1024 + 1]).is_err());
}

#[test]
fn script_checks_reject_unsupported_languages_and_sparse_dialogue() {
    for (tag, text) in [
        ("ko", "안녕하세요"),
        ("hi", "नमस्ते"),
        ("th", "สวัสดี"),
        ("ru", "Привет"),
    ] {
        assert!(subtitle_text::dialogue(&dialogue(&[text]), tag, true));
    }
    let chinese = dialogue(&["今天天气真好"]);
    assert!(!subtitle_text::matches(&chinese, "und", true));
    assert!(!subtitle_text::matches(&chinese, "ja", false));
    assert!(!subtitle_text::matches(&chinese, "en", true));
    assert!(subtitle_text::matches(
        &dialogue(&["今天真好あ"]),
        "zh",
        false
    ));
    assert!(!subtitle_text::matches(
        &dialogue(&["今天真好a"]),
        "en",
        true
    ));
    let unsupported = dialogue(&["هذه جملة طويلة باللغة العربية عن الحياة والسفر إلى بلد آخر"; 10]);
    assert_eq!(subtitle_text::detected(&unsupported), None);
    let long = "明天我们一起去公园看花吧。".repeat(30);
    let sparse = dialogue(&[long.as_str(), "1", "2", "3", "4", "5"]);
    assert_eq!(subtitle_text::detected(&sparse), None);
}

#[test]
fn search_requires_a_single_exact_identifier_in_both_label_and_path() {
    let allow: fn(&str, &str) -> bool = |_, _| true;
    for wrong in [
        "1TST-001",
        "TST-001a",
        "TST-002",
        "TST-001 TST-003",
        "no code",
    ] {
        assert!(!matches(wrong, "TST-001", allow));
    }
    assert!(!matches("TST-001", "TST-001", |_, _| false));
    let body = r#"<table class="sub-table"><tr><td>
        <a href="/bad">TST-001</a>
        <a href="/subs/1/TST-001.srt">TST-001</a>
        <a href="/subs/1/TST-001.html">TST-002</a>
        <a href="/subs/1/TST-002.html">TST-001</a>
        <a href="/subs/2/TST-001.html">tst-001</a>
        <a href="/subs/2/TST-001.html">TST-001</a>
        <a href="/subs/3/TST-001.html">TST-001</a>
        <a href="/subs/4/TST-001.html">TST-001</a>
        <a href="/subs/5/TST-001.html">TST-001</a>
    </td></tr></table>"#;
    let results = pages(body.as_bytes(), "TST-001", allow).unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].path(), "/subs/2/TST-001.html");
    assert_eq!(results[2].path(), "/subs/4/TST-001.html");
    assert!(pages(&[0xff], "TST-001", allow).is_err());
}

#[test]
fn exact_language_outranks_script_aliases_and_excludes_partial_or_generated_tracks() {
    let item = |id, lang| json!({"attributes":{"moviehash_match":true,"language":lang,"files":[{"file_id":id}]}});
    let mut data = vec![
        item(1, "簡體中文"),
        item(2, "zh-CN"),
        item(3, "en"),
        item(4, "und"),
        item(6, "zh-TW"),
    ];
    for key in ["foreign_parts_only", "machine_translated", "ai_translated"] {
        let mut row = item(5, "zh-CN");
        row["attributes"][key] = json!(true);
        data.push(row);
    }
    let result = candidates(&json!({"data":data}), "zh-CN", false);
    assert_eq!(result.iter().map(|r| r.id).collect::<Vec<_>>(), [2, 1, 6]);
    assert!(result.iter().all(|r| r.matched));
}

#[test]
fn bitmap_script_and_private_failure_notice_follow_intake_rules() {
    assert!(crate::intake::bitmap_matches("zh-tw.sup", "zh-Hant"));
    assert!(!crate::intake::bitmap_matches("zh-tw.sup", "zh-Hans"));
    let (_, body) =
        crate::intake::failure_notice("failed", "av", "/secret.mkv", "转写", "secret").unwrap();
    assert!(!body.contains("secret"));
    assert!(crate::intake::failure_notice("done", "av", "/secret.mkv", "转写", "secret").is_none());
}
