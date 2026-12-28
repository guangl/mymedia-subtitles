use super::{align, parse, render};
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
