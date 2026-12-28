use super::{Cue, align, parse, render, render_text, verify_rendered};
#[test]
fn validates_srt_and_resists_ambiguous_shifts() {
    let cues = parse("1\r\n00:00:01,010 --> 00:00:02,030\r\n中文\r\n".as_bytes()).unwrap();
    assert!(render(&cues, 1., 0).is_err());
    assert!(render(&cues, 3., -1100).is_err());
    assert!(render(&cues, 3., 500).unwrap().contains("00:00:01,510"));
    assert_eq!(align(&cues, &[0; 32000]), 0);
    assert!(parse(b"1\n00:00:04,000 --> 00:00:01,000\ntest").is_err());
    assert!(parse(b"1\n00:64:04,000 --> 00:00:01,000\ntest").is_err());
}

#[test]
fn recovers_constant_delay_from_non_periodic_sound() {
    let cues=parse(b"1\n00:00:01,000 --> 00:00:02,000\nline\n\n2\n00:00:03,000 --> 00:00:04,000\nline\n\n3\n00:00:08,000 --> 00:00:09,000\nline").unwrap();
    let mut pcm = vec![0; 150 * 1600];
    for start in [20, 40, 90] {
        pcm[start * 1600..(start + 10) * 1600].fill(30);
    }
    assert_eq!(align(&cues, &pcm), 1000);
    pcm.fill(30);
    assert_eq!(align(&cues, &pcm), 0);
}

#[test]
fn rejects_malformed_timestamps_text_order_and_cue_overflow() {
    let line = "1\n00:00:01,000 --> 00:00:02,000\nhello";
    for stamp in [
        "25:00:00,000",
        "00:00:60,000",
        "00:00:01,12",
        "00:00:0X,000",
    ] {
        assert!(parse(line.replace("00:00:01,000", stamp).as_bytes()).is_err());
    }
    for text in [
        " ".to_owned(),
        "a\0b".to_owned(),
        "a-->b".to_owned(),
        "x".repeat(4001),
    ] {
        assert!(parse(line.replace("hello", &text).as_bytes()).is_err());
    }
    assert!(parse(format!("{line}\n\n{}", line.replace("01,000", "00,000")).as_bytes()).is_err());
    assert!(parse(b"").is_err());
    assert!(parse(&[255]).is_err());
    assert!(parse(format!("{line}\n\n").repeat(10001).as_bytes()).is_err());
}

#[test]
fn structured_cues_cannot_inject_srt_blocks_or_bypass_limits() {
    let mut cue = Cue {
        start: 0,
        end: 1000,
        text: "本集".into(),
    };
    assert!(render_text(&vec![cue.clone(); 10001], 20., 0).is_err());
    for text in ["hello\n\n2", "hello --> there", " ", &"a".repeat(4001)] {
        cue.text = text.into();
        assert!(render_text(std::slice::from_ref(&cue), 20., 0).is_err());
    }
}

#[test]
fn only_the_requested_shift_can_change_remote_cues() {
    let cues = parse(b"1\n00:00:01,000 --> 00:00:02,000\nHello").unwrap();
    let result = render_text(&cues, 4., -500).unwrap();
    assert!(verify_rendered(&cues, 4., -500, 1, &result).is_ok());
    assert!(verify_rendered(&cues, 4., -500, 0, &result).is_err());
    assert!(verify_rendered(&cues, 4., -500, 1, &"a".repeat(4 * 1024 * 1024 + 1)).is_err());
    assert!(verify_rendered(&cues, 4., i64::MAX, 1, &result).is_err());
    for changed in [
        "bad".to_owned(),
        result.repeat(2),
        result.replace("00,500", "00,600"),
        result.replace("01,500", "01,600"),
        result.replace("Hello", "World"),
    ] {
        assert!(verify_rendered(&cues, 4., -500, 1, &changed).is_err());
    }
}
