use super::{CONTEXT, STEP, Segment, check_size, finish};
use crate::Cue;
#[test]
fn segment_ownership_clips_progress_but_keeps_full_dialogue() {
    assert!(check_size(4 << 20, 10000).is_ok());
    assert!(check_size((4 << 20) + 1, 1).is_err());
    assert!(check_size(0, 10001).is_err());
    assert!(finish(vec![]).is_err());
    let a = Segment::new(0, 2 * STEP);
    let b = Segment::new(STEP, 2 * STEP);
    assert_eq!(
        (a.offset(), b.offset(), b.length()),
        (0, STEP - CONTEXT, STEP + CONTEXT)
    );
    assert_eq!(
        (a.percent(100), b.percent(0), b.percent(100)),
        (50, 50, 100)
    );
    assert!(a.parse(b" \n").unwrap().is_empty());
    assert!(a.parse(b"bad").is_err());
    assert!(a.parse(b"1\n00:07:01,000 --> 00:07:02,000\nlate").is_err());
    let mut out = a.parse(b"1\n00:00:01,000 --> 00:00:02,000\nfirst").unwrap();
    let line = |start, text: &str| Cue {
        start,
        end: start + 2000,
        text: text.into(),
    };
    a.append(&mut out, vec![line(STEP - 1000, "edge")]);
    assert_eq!(out.len(), 1);
    b.append(
        &mut out,
        vec![
            line(100, "early"),
            line(4000, "edge"),
            line(5000, "edge "),
            line(8000, "last"),
        ],
    );
    out.reverse();
    let cues = finish(out).unwrap();
    assert_eq!(cues.len(), 3);
    assert_eq!((cues[1].start, cues[1].end), (STEP - 1000, STEP + 2000));
}
#[test]
fn overlapping_different_text_is_not_merged() {
    let segment = Segment::new(0, STEP + 1);
    let mut out = Vec::new();
    for word in ["first", "second"] {
        segment.append(
            &mut out,
            vec![Cue {
                start: 1000,
                end: 1500,
                text: word.into(),
            }],
        );
    }
    assert_eq!(out.len(), 2);
}

#[test]
fn clips_only_the_last_whisper_cue_crossing_the_chunk_boundary() {
    let first = Segment::new(0, 1_421_003);
    let tail = b"36\n00:04:58,860 --> 00:05:07,220\ntext\n";
    assert_eq!(first.parse(tail).err(), Some("转写片段时间超出范围"));
    let corrected = first.parse_whisper(tail).unwrap();
    assert_eq!((corrected[0].start, corrected[0].end), (298_860, 305_000));
    let segment = Segment::new(900_000, 1_421_003);
    let data = b"1\n00:05:07,000 --> 00:05:12,000\ntext\n";
    assert!(segment.parse(data).is_err());
    let cues = segment.parse_whisper(data).unwrap();
    assert_eq!((cues[0].start, cues[0].end), (307_000, 310_000));
    assert!(segment.parse_whisper(b"  ").unwrap().is_empty());
    for end in ["10,100", "15,000"] {
        let srt = format!("1\n00:05:09,900 --> 00:05:{end}\nend");
        assert_eq!(
            segment.parse_whisper(srt.as_bytes()).unwrap()[0].end,
            310_000
        );
    }
    for invalid in [
        "1\n00:05:10,001 --> 00:05:10,200\npadding",
        "1\n00:05:09,900 --> 00:05:15,001\noverflow",
        "bad",
        "1\n00:05:10,000 --> 00:05:11,000\nlate",
        "1\n00:05:09,000 --> 00:05:16,000\nlate",
        "1\n00:05:07,000 --> 00:05:11,000\nfirst\n\n2\n00:05:08,000 --> 00:05:12,000\nlast",
    ] {
        assert!(segment.parse_whisper(invalid.as_bytes()).is_err());
    }
}
