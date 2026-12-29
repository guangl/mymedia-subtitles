use super::{Cue, align, parse, render, render_text, verify_rendered};
use super::{eligibility, providers};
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

#[test]
fn intake_does_not_promote_rechecks_and_respects_review() {
    assert!(!super::eligibility::intake(
        true, false, false, true, true, true
    ));
    assert!(super::eligibility::intake(
        false, false, false, true, false, false
    ));
    let mut v = super::eligibility::Evidence {
        present: true,
        chinese: true,
        explicit: false,
        covered: false,
        embedded: true,
        sidecar: false,
        unknown_sidecar: false,
        unreviewed: true,
        hard: false,
        missing: false,
        automatic: true,
        review: false,
    };
    assert!(!v.needed(false));
    assert!(v.needed(true));
    v.explicit = true;
    assert!(v.needed(false));
    v.covered = true;
    assert!(v.timing(true, false));
    assert!(!v.timing(true, true));
    v.review = true;
    assert!(!v.timing(true, false));
}

#[test]
fn revalidates_subtitle_ownership_and_public_identity() {
    let stage = || eligibility::Stage {
        task_changed: false,
        unavailable: false,
        stale: false,
        permissions_changed: false,
        disabled: false,
        language_changed: false,
        identity_changed: false,
        timing: false,
        eligible_timing: false,
        needed: true,
        automatic: true,
        review: false,
        covered: false,
    };
    let state = |facts: eligibility::Stage<bool>| {
        facts
            .transitions()
            .into_iter()
            .find(|v| v.0)
            .map_or("running", |v| v.1)
    };
    assert_eq!(state(stage()), "running");
    assert_eq!(
        state(eligibility::Stage {
            covered: true,
            needed: false,
            ..stage()
        }),
        "done"
    );
    assert_eq!(
        state(eligibility::Stage {
            permissions_changed: true,
            covered: true,
            ..stage()
        }),
        "paused"
    );
    assert_eq!(
        state(eligibility::Stage {
            stale: true,
            disabled: true,
            ..stage()
        }),
        "cancelled"
    );
    assert_eq!(
        state(eligibility::Stage {
            identity_changed: true,
            ..stage()
        }),
        "queued"
    );
    assert_eq!(
        state(eligibility::Stage {
            automatic: false,
            needed: false,
            ..stage()
        }),
        "failed"
    );
    assert_eq!(
        state(eligibility::Stage {
            timing: true,
            ..stage()
        }),
        "queued"
    );
    let mut claim = eligibility::Claim {
        automatic: true,
        review: true,
        covered: true,
    };
    assert_eq!(
        claim
            .stop(false, eligibility::tests::enabled(true))
            .unwrap()
            .0,
        "done"
    );
    assert_eq!(
        claim
            .stop(true, eligibility::tests::enabled(false))
            .unwrap()
            .0,
        "paused"
    );
    assert!(
        claim
            .stop(true, eligibility::tests::enabled(true))
            .is_none()
    );
    assert!(claim.skip_review(false));
    assert_eq!(claim.follow_up("done", false, "检查"), Some("检查"));
    assert!(claim.follow_up("done", true, "检查").is_none());
    assert!(claim.follow_up("failed", false, "检查").is_some());
    assert!(claim.follow_up("queued", false, "检查").is_none());
    claim.automatic = false;
    assert_eq!(
        claim
            .stop(false, eligibility::tests::enabled(false))
            .unwrap()
            .0,
        "cancelled"
    );
    claim.review = false;
    assert_eq!(
        claim
            .stop(false, eligibility::tests::enabled(false))
            .unwrap()
            .0,
        "failed"
    );
    assert!(!eligibility::valid_duration(0.));
    assert!(eligibility::valid_duration(21600.));
    assert!(!eligibility::valid_duration(21601.));
    assert!(eligibility::restart(true, false, true, true));
    assert!(eligibility::reset_source(true, false, true, true, false));
    assert!(!eligibility::trusted(true, true, true));
    let public = |consistent| eligibility::PublicIdentity {
        public: true,
        identified: true,
        refreshed: true,
        healthy: true,
        collected: true,
        trusted_title: true,
        explicit_year: true,
        unspecified_year: false,
        dated: true,
        no_date: false,
        consistent,
    };
    assert!(public(true).eligible());
    assert!(!public(false).eligible());
    let existing = || eligibility::Existing {
        automatic: true,
        inactive: false,
        same_version: true,
        completed: true,
        queued: false,
        failed: false,
        reserved: false,
        timing: false,
    };
    assert!(existing().revisit(true));
    assert!(existing().replace(true, true, false, false));
    assert!(!existing().replace(true, true, false, true));
    assert!(eligibility::completed(true, false));
    assert!(eligibility::review(false, true));
    assert!(eligibility::enabled(true, true, true, false));
    assert!(providers::recovery(true, false, providers::BUSY).unwrap().0);
    assert!(
        !providers::recovery(true, false, providers::UNAVAILABLE)
            .unwrap()
            .0
    );
    assert!(providers::recovery(false, false, providers::BUSY).is_none());
    assert!(providers::recovery(true, true, providers::BUSY).is_none());
    assert!(providers::recovery(true, false, "未知").is_none());
}

#[test]
fn only_uses_chinese_probe_summary_when_tracks_are_unavailable() {
    assert!(super::captions::legacy_embedded("zh-CN", true, false));
    assert!(!super::captions::legacy_embedded("en-US", true, false));
    assert!(!super::captions::legacy_embedded("zh-CN", true, true));
}

#[test]
fn publication_is_atomic_and_busy_retry_is_limited_to_automatic_fills() {
    assert!(!crate::eligibility::controllable(true, true));
    assert!(crate::eligibility::controllable(false, true));
    assert!(crate::eligibility::controllable(true, false));
    for (auto, review, expected) in [
        (true, false, true),
        (true, true, false),
        (false, false, false),
    ] {
        let fill = crate::eligibility::retry_fill(auto, review);
        assert_eq!(crate::eligibility::busy_retry(true, true, fill), expected);
        assert!(!crate::eligibility::busy_retry(false, true, fill));
        assert!(!crate::eligibility::busy_retry(true, false, fill));
    }
}
