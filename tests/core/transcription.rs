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
