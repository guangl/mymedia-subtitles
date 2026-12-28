use super::{Output, destination, publish};
use crate::mymedia::subtitles::v1::LookupRequest;
use std::fs;
use subtitle_core::providers::Track;
use tempfile::tempdir;

#[tokio::test]
async fn scoped_output_never_replaces_an_existing_file_or_translates_a_native_track() {
    let tmp = tempdir().unwrap();
    for invalid in [
        "../escape.srt",
        "/film.srt",
        "x/y.srt",
        "x.exe",
        ".srt",
        "x.srt ",
    ] {
        assert!(destination(tmp.path(), invalid).is_err());
    }
    let path = destination(tmp.path(), "Episode.zh.srt").unwrap();
    let output = Output {
        target: Some(path.clone()),
    };
    let input = LookupRequest {
        translate: true,
        destination: "Episode.zh.srt".into(),
        ..Default::default()
    };
    let mut tracks = [Track {
        label: "zh".into(),
        srt: "已匹配".into(),
        matched: true,
        source: "fixture",
    }];
    let (written, translated) = output.finish(&input, &mut tracks).await.unwrap();
    assert_eq!(written, input.destination);
    assert!(!translated);
    assert!(publish(&path, "new").is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "已匹配");
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    let output = Output { target: Some(path) };
    assert_eq!(
        output.finish(&input, &mut []).await.unwrap(),
        (String::new(), false)
    );
}
