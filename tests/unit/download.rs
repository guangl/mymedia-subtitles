use super::Output;
use crate::mymedia::subtitles::v1::LookupRequest;
use subtitle_core::providers::Track;

#[tokio::test]
async fn rejects_file_outputs_and_never_translates_a_native_track() {
    let mut input = LookupRequest {
        translate: true,
        destination: "Episode.zh.srt".into(),
        ..Default::default()
    };
    assert!(Output::request(&input, None).is_err());
    input.destination.clear();
    let mut tracks = [Track {
        label: "zh".into(),
        srt: "已匹配".into(),
        matched: true,
        source: "fixture",
    }];
    assert!(!Output.finish(&input, &mut tracks).await.unwrap());
    assert_eq!(tracks[0].srt, "已匹配");
    assert!(!Output.finish(&input, &mut []).await.unwrap());
}
