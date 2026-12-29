use super::{Inspector, checked, identity, native, whisper};
use crate::{Cue, parse, timing::Alignment};
use serde_json::json;
fn line(start: i64) -> Cue {
    Cue {
        start,
        end: start + 1000,
        text: "Hello".into(),
    }
}

#[test]
fn identifies_the_same_rejected_track_across_repackaged_srt_files() {
    let first = parse(b"1\n00:00:00,500 --> 00:00:01,500\nHello\n").unwrap();
    let repacked = parse(b"\xef\xbb\xbf9\r\n00:00:00.500 --> 00:00:01.500\r\nHello\r\n").unwrap();
    assert_eq!(identity(&first), identity(&repacked));
    assert_ne!(identity(&first), identity(&[line(600)]));
    let mut inspector = Inspector::default();
    inspector.reject_candidate();
    assert!(inspector.rejected() && inspector.refused.is_empty());
    inspector.reject_timeline(&first);
    inspector.reject_timeline(&repacked);
    assert_eq!(inspector.refused.len(), 1);
    assert!(inspector.rejected());
}

#[test]
fn keeps_native_timing_and_rechecks_shifted_edges() {
    let cues = [line(500), line(13_000)];
    assert!(native(&cues, 12.).is_none());
    assert_eq!(native(&cues, 14.).unwrap().offset, 0);
    assert!(checked(&cues, 14., Alignment::Consistent(-600)).is_none());
    assert!(checked(&cues, 14., Alignment::Consistent(300)).is_none());
    assert!(checked(&cues, 14., Alignment::Conflict).is_none());
    let synced = checked(&cues, 14., Alignment::Consistent(0)).unwrap();
    assert_eq!(synced.offset, 0);
    assert!(synced.detail.contains("时间一致"));
}

#[test]
fn reads_word_onsets_without_substituting_whisper_segment_times() {
    let mut report = json!({"transcription": [{
        "offsets": {"from":0,"to":9500}, "tokens":[
            {"text":"[BEG]", "id":50364, "p":0.9, "t_dtw":-1},
            {"text":" Light", "id":123, "p":0.83, "t_dtw":379},
            {"text":"house", "id":191, "p":0.98, "t_dtw":390},
            {"text":" opens!", "id":42, "p":0.9, "t_dtw":442}
        ]
    }]});
    let words = whisper::words(report.to_string().as_bytes()).unwrap();
    assert_eq!(words.len(), 2);
    assert_eq!(
        (words[0].text.as_str(), words[0].onset),
        ("lighthouse", 3790)
    );
    assert_eq!((words[1].text.as_str(), words[1].onset), ("opens", 4420));
    for invalid in [-1, 2999] {
        report["transcription"][0]["tokens"][1]["t_dtw"] = json!(invalid);
        assert!(whisper::words(report.to_string().as_bytes()).is_none());
    }
    assert!(whisper::words(b"{}").is_none());
}

#[test]
fn japanese_tokens_keep_independent_onsets_and_ignore_broken_utf8_fragments() {
    let mut report = json!({"transcription":[{"tokens":[
        {"text":"今日は","id":123,"p":0.93,"t_dtw":19},
        {"text":"x","id":124,"p":0.65,"t_dtw":30},
        {"text":"晴れ","id":125,"p":0.81,"t_dtw":48}
    ]}]})
    .to_string()
    .into_bytes();
    let fragment = report.windows(3).position(|v| v == b"\"x\"").unwrap() + 1;
    report[fragment] = 0xe3;
    assert!(whisper::words(&report).is_none());
    let result = whisper::japanese_words(&report).unwrap();
    assert_eq!(result.len(), 3);
    assert!(result[1].text.is_empty() && result[1].confidence == 0.);
    assert_eq!((result[0].text.as_str(), result[0].onset), ("今日は", 190));
    assert_eq!((result[2].text.as_str(), result[2].onset), ("晴れ", 480));
    assert_eq!(result[2].confidence, 0.81);
    for invalid in [-0.1, 1.1] {
        let report = json!({"transcription":[{"tokens":[{"text":"晴れ","id":122,"p":invalid,"t_dtw":123}]}]});
        assert!(whisper::japanese_words(report.to_string().as_bytes()).is_none());
    }
}

#[test]
fn short_fragments_cannot_consume_the_sampling_budget_for_a_later_edition() {
    let verifier = whisper::Japanese::default();
    assert!(verifier.additional(vec![0, 58, 116], 900.).is_empty());
    assert!(verifier.additional(vec![0, 580], 900.).is_empty());
    assert_eq!(verifier.additional(vec![0, 145, 580], 900.), [0, 145, 580]);
}

#[test]
fn chinese_tokens_require_detected_speech_and_preserve_distinct_dtw_positions() {
    let mut report = json!({
        "params":{"language":"zh"},
        "transcription":[{"tokens":[
            {"text":"明天","id":220,"p":0.95,"t_dtw":18},
            {"text":"天氣","id":221,"p":0.81,"t_dtw":44},
            {"text":"x","id":222,"p":0.85,"t_dtw":48},
            {"text":"很好","id":223,"p":0.13,"t_dtw":86}
        ]}]
    });
    assert!(whisper::chinese_words(report.to_string().as_bytes()).is_none());
    for lang in ["ja", "en", "auto", ""] {
        report["result"] = json!({"language":lang});
        assert!(whisper::chinese_words(report.to_string().as_bytes()).is_none());
    }
    report["result"] = json!({"language":"zh"});
    let mut bytes = report.to_string().into_bytes();
    let broken = bytes.windows(3).position(|b| b == b"\"x\"").unwrap() + 1;
    bytes[broken] = 0xe3;
    let words = whisper::chinese_words(&bytes).unwrap();
    assert_eq!(words.len(), 4);
    assert_eq!((words[0].text.as_str(), words[0].onset), ("明天", 180));
    assert_eq!((words[1].text.as_str(), words[1].onset), ("天气", 440));
    assert!(words[2].text.is_empty() && words[2].confidence == 0.);
    assert_eq!(words[3].confidence, 0.13);
    report["transcription"][0]["tokens"][1]["t_dtw"] = json!(-1);
    assert!(whisper::chinese_words(report.to_string().as_bytes()).is_none());
}

#[test]
fn checks_whisper_heads_and_multilingual_support_without_a_model_file() {
    let header = |vocab: u32, audio: u32, text: u32| {
        let mut bytes = [0u8; 40];
        for (index, value) in [(0, 0x67676d6c), (1, vocab), (5, audio), (9, text)] {
            bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes
    };
    assert_eq!(whisper::preset(&[0; 40], false), None);
    for (n, name) in [(4, "tiny"), (6, "base"), (12, "small"), (24, "medium")] {
        assert_eq!(
            whisper::preset(&header(51864, n, n), false).unwrap(),
            format!("{name}.en")
        );
        assert_eq!(whisper::preset(&header(51864, n, n), true), None);
        assert_eq!(whisper::preset(&header(51865, n, n), true), Some(name));
    }
    assert_eq!(whisper::preset(&header(51865, 32, 32), true), None);
    assert_eq!(
        whisper::preset(&header(51866, 32, 32), true),
        Some("large.v3")
    );
    assert_eq!(
        whisper::preset(&header(51866, 32, 4), true),
        Some("large.v3.turbo")
    );
}
#[test]
fn limits_recognition_output_and_suppresses_non_chinese_words() {
    assert!(whisper::words(&vec![0; 524289]).is_none());
    let report = |text: &str| {
        serde_json::to_vec(&json!({"result":{"language":"zh"},"transcription":[{"tokens":[{"id":1,"t_dtw":1,"p":0.8,"text":text}]}]})).unwrap()
    };
    for text in ["a ".repeat(513), "�".repeat(513)] {
        assert!(whisper::chinese_words(&report(&text)).is_none());
    }
    let words = whisper::chinese_words(&report("word")).unwrap();
    assert!(words[0].text.is_empty());
    assert_eq!(words[0].confidence, 0.);
}
