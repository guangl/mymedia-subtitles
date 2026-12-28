use super::{Inventory, ManagedTracks, SidecarKind, index};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::{ffi::OsString, os::unix::ffi::OsStringExt};

fn classify(path: &Path) -> SidecarKind {
    match path.extension().and_then(|s| s.to_str()) {
        Some("srt") => SidecarKind::SubRip,
        Some("ass") => SidecarKind::TextOrPgs,
        _ => SidecarKind::Other,
    }
}

#[test]
fn inventory_matches_the_longest_stem_and_requires_evidence_for_unlabelled_srt() {
    let names = vec![
        "Film.mkv",
        "Film.extended.mkv",
        "Cut.mkv",
        "Cut.mp4",
        "Unlabelled.mkv",
        "Other.mkv",
    ];
    let paths = [
        "/",
        "Other.srt",
        "Other.fr.srt",
        "Other.extra.srt",
        "Other.ja.sub",
        "Subs/Film.en.srt",
        "Film.en.forced.srt",
        "Film.extended.zh.ass",
        "Film.extended.en.srt",
        "Cut.srt",
        "Cut.zh.srt",
        "Unlabelled.srt",
        "Unlabelled.en.srt",
        "Unlabelled.zh.srt",
        "Unlabelled.forced.zh.srt",
    ]
    .map(PathBuf::from)
    .to_vec();
    let mut imports = vec![];
    let found = index(names.clone(), paths, &mut imports, "zh-CN", true, classify);
    assert_eq!(found["Film.mkv"].sidecar, Some("no"));
    assert!(!found["Film.mkv"].target);
    assert!(found["Film.extended.mkv"].target);
    assert!(!found["Unlabelled.mkv"].target);
    assert_eq!(found["Unlabelled.mkv"].pending.len(), 2);
    assert!(!found["Unlabelled.mkv"].pending[0].labelled);
    assert!(found["Unlabelled.mkv"].pending[1].labelled);
    for video in ["Cut.mkv", "Cut.mp4"] {
        assert_eq!(found[video].pending.len(), 1);
        assert!(!found[video].pending[0].unique_video);
    }
    assert!(
        imports
            .iter()
            .all(|(video, _, suffix)| !video.starts_with("Cut")
                && !suffix.contains("forced")
                && !suffix.ends_with("sub")
                && !suffix.contains("extra"))
    );
    let direct = index(
        names,
        vec!["Film.zh.srt".into()],
        &mut vec![],
        "zh",
        false,
        classify,
    );
    assert!(direct["Film.mkv"].target);
}

#[test]
fn managed_copies_require_the_same_language_for_timing_verification() {
    let mut fresh = Inventory::default();
    ManagedTracks::default().observe(&mut fresh, "mymedia.en.srt".into(), true, "en");
    assert!(!fresh.check_timing_copy);
    let mut scan = ManagedTracks::default();
    let mut state = Inventory::default();
    for (name, text) in [
        ("/", true),
        ("Film.en.idx", false),
        ("mymedia.en.srt", true),
        ("import-abcdef0123456789.zh-Hans.ass", true),
        ("import-abcdef0123456789.sdh.zh-Hans.srt", true),
        ("mymedia.zh.srt", true),
    ] {
        assert!(!state.check_timing_copy);
        scan.observe(&mut state, name.into(), text, "zh-CN");
    }
    assert!(state.check_timing_copy && state.target);
    assert_eq!(state.obsolete, [PathBuf::from("mymedia.en.srt")]);
    scan.observe(&mut state, "mymedia.en.srt".into(), true, "");
    assert_eq!(state.obsolete.len(), 1);
}

#[cfg(unix)]
#[test]
fn invalid_unicode_does_not_identify_a_sidecar() {
    let path = PathBuf::from(OsString::from_vec(b"Movie.\xff.srt".to_vec()));
    assert!(
        index(
            vec!["Movie.mkv"],
            vec![path],
            &mut vec![],
            "zh",
            true,
            classify
        )
        .is_empty()
    );
}
