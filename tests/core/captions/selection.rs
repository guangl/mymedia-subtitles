use super::{label, partial};
use super::{sidecar_candidates, stream_candidates};
use serde_json::json;
use std::path::{Path, PathBuf};

#[test]
fn archive_labels_retain_track_qualifiers_after_a_rename() {
    assert_eq!(label("It.en.srt", "It", false), "en.srt");
    assert_eq!(label("It.srt", "New title", false), "");
    assert_eq!(
        label("A.film.[eng].sdh.srt", "New title", false),
        ".[eng].sdh"
    );
    assert_eq!(label("en.srt", "", true), "en.srt");
    for name in [
        "Old.forced.en.srt",
        "Old.ja.signs.srt",
        "Old.commentary.[de].ass",
    ] {
        assert!(partial(label(name, "New title", false)), "{name}");
    }
}

#[test]
fn ordering_prefers_dialogue_and_prevents_chained_translation() {
    let paths = [
        "/",
        "Movie.en.srt",
        "Movie.fr.srt",
        "Movie.ja.srt",
        "Movie.zh.forced.srt",
        "Movie.zh.sdh.srt",
        "saved/mymedia.en.srt",
        "archive/Old.zh.default.srt",
    ]
    .map(PathBuf::from);
    let result: Vec<_> = sidecar_candidates(
        paths.to_vec(),
        6,
        "Movie",
        Some(Path::new("saved")),
        Some(&json!({"tag":"en"})),
        "zh-CN",
    )
    .map(|candidate| (candidate.path, candidate.target, candidate.visible))
    .collect();
    assert_eq!(
        result,
        [
            (7, true, false),
            (5, true, true),
            (1, false, true),
            (3, false, true),
            (2, false, true)
        ]
        .map(|(i, target, visible)| (paths[i].clone(), target, visible))
    );
    let candidates = || vec!["saved/mymedia.en.srt".into()];
    for previous in [None, Some(&json!({"tag":"en"}))] {
        assert!(
            sidecar_candidates(
                candidates(),
                1,
                "Movie",
                Some(Path::new("saved")),
                previous,
                "en"
            )
            .next()
            .unwrap()
            .target
        );
    }
    assert_eq!(label("Unknown", "Film", false), "");
}

#[test]
fn embedded_order_preserves_original_subtitle_stream_numbers() {
    let info = json!({"streams":[
        {"codec_type":"audio"},
        {"codec_type":"subtitle", "codec_name":"bitmap"},
        {"codec_type":"subtitle", "codec_name":"srt","tags":{"title":"Signs"}},
        {"codec_type":"subtitle", "codec_name":"srt","disposition":{"forced":1}},
        {"codec_type":"subtitle", "codec_name":"srt","disposition":{"comment":1}},
        {"codec_type":"subtitle", "codec_name":"srt","tags":{"language":"eng"}},
        {"codec_type":"subtitle", "codec_name":"srt","tags":{"language":"zh"},"disposition":{"hearing_impaired":1}},
        {"codec_type":"subtitle", "codec_name":"srt","tags":{"language":"zh"}}
    ]});
    let streams = stream_candidates(&info, "zh", |c| c == "srt");
    assert_eq!(
        streams
            .iter()
            .map(|s| (s.index, s.target))
            .collect::<Vec<_>>(),
        [(6, true), (5, true), (4, false)]
    );
    assert!(stream_candidates(&json!({}), "zh", |_| true).is_empty());
}
