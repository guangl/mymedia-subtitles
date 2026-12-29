use super::{Claim, Evidence, Existing, PublicIdentity, Stage};
pub(crate) fn enabled(value: bool) -> impl FnOnce() -> bool {
    move || value
}
#[test]
fn task_claims_respect_coverage_and_manual_review() {
    for automatic in [true, false] {
        for review in [true, false] {
            for covered in [true, false] {
                let claim = Claim {
                    automatic,
                    review,
                    covered,
                };
                let state = claim.stop(false, enabled(false)).unwrap().0;
                assert_eq!(
                    state,
                    match (automatic, review, covered) {
                        (true, _, true) => "done",
                        (false, false, _) => "failed",
                        _ => "cancelled",
                    }
                );
                assert!(claim.stop(true, enabled(true)).is_none());
                assert_eq!(claim.stop(true, enabled(false)).is_some(), automatic);
                for hard in [true, false] {
                    assert_eq!(claim.skip_review(hard), automatic && review && !hard);
                    for (state, detail) in [
                        ("failed", "画面核查未完成，继续查找字幕"),
                        ("done", "ok"),
                        ("paused", ""),
                    ] {
                        assert_eq!(
                            claim.follow_up(state, hard, "ok"),
                            (automatic && review && !hard && !detail.is_empty()).then_some(detail)
                        );
                    }
                }
            }
        }
    }
    for (d, ok) in [
        (0., false),
        (1., true),
        (21600., true),
        (21601., false),
        (f64::NAN, false),
    ] {
        assert_eq!(super::valid_duration(d), ok)
    }
    for (op, s) in [
        ("captionReset", "reset"),
        ("captionMissing", "missing"),
        ("captionHard", "hard"),
        ("other", ""),
    ] {
        assert_eq!(super::manual_review(op), s)
    }
}
#[test]
fn evidence_and_lease_priority_protect_existing_tracks() {
    let mut e = Evidence {
        present: true,
        chinese: true,
        explicit: true,
        covered: true,
        embedded: false,
        sidecar: true,
        unknown_sidecar: false,
        unreviewed: true,
        hard: false,
        missing: false,
        automatic: true,
        review: false,
    };
    assert!(!e.needed(false));
    assert!(e.timing(true, false));
    assert!(e.enqueue(true, false));
    e.present = false;
    assert!(!e.timing(true, false));
    let previous = Existing {
        automatic: true,
        inactive: false,
        same_version: true,
        completed: true,
        queued: false,
        failed: false,
        reserved: false,
        timing: false,
    };
    assert!(previous.revisit(true));
    assert!(previous.replace(true, true, false, false));
    let state = Stage {
        task_changed: false,
        unavailable: false,
        stale: true,
        permissions_changed: true,
        disabled: true,
        language_changed: true,
        identity_changed: false,
        timing: true,
        eligible_timing: true,
        needed: true,
        automatic: true,
        review: false,
        covered: true,
    };
    assert_eq!(
        state.transitions().into_iter().find(|s| s.0).unwrap().1,
        "cancelled"
    );
    assert!(
        !PublicIdentity {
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
            consistent: false
        }
        .eligible()
    );
    assert!(super::intake(false, false, false, false, true, true));
    assert!(super::timing_candidate(false, true, false, false));
    assert!(!super::enabled(true, true, false, true));
    assert!(!super::trusted(true, true, true));
    assert!(!super::completed(true, true));
    assert!(super::review(false, true));
    assert!(super::restart(true, false, true, true));
    assert!(super::reset_source(true, false, true, false, true));
    assert!(super::review_again(true, true, true, true));
    assert!(!super::backfill(
        true,
        false,
        super::private(false, true),
        true
    ));
    assert_eq!(
        super::caption_state(false, false, true, false, false, true)[1],
        (true, "track")
    );
    assert!(!super::editable(false, false, true, false, true, true));
    assert!(super::busy_retry(
        true,
        true,
        super::retry_fill(true, false)
    ));
    assert!(!super::controllable(true, true));
}
