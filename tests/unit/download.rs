use super::{Output, translate};
use crate::mymedia::subtitles::v1::LookupRequest;
use connectrpc::ErrorCode;
use std::{env, process::Command};
use subtitle_core::providers::Track;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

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
    assert!(super::setting("MYMEDIA_ABSENT_TRANSLATION_SETTING_FOR_TEST").is_err());
    tracks[0].matched = false;
    input.translate = false;
    assert!(!Output.finish(&input, &mut tracks).await.unwrap());
}
#[tokio::test]
async fn rejects_missing_malformed_oversized_or_wrong_language_translations() {
    let input = LookupRequest {
        language: "zh".into(),
        duration: 8.,
        ..Default::default()
    };
    let text = "1\n00:00:00,500 --> 00:00:02,000\nWe finally reached the train station.\n";
    for (status, body, extra, code) in [
        (503, "".into(), 0, ErrorCode::Unavailable),
        (200, "bad".into(), 0, ErrorCode::Unavailable),
        (200, "x".repeat(524289), 0, ErrorCode::Unavailable),
        (200, "{".into(), 100, ErrorCode::Unavailable),
        (
            200,
            r#"{"translations":["Tonight we will catch the last bus home."]}"#.into(),
            0,
            ErrorCode::DataLoss,
        ),
    ] {
        let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = format!("http://{}", tcp.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = tcp.accept().await.unwrap();
            let mut buf = [0; 4096];
            let n = socket.read(&mut buf).await.unwrap();
            assert!(n > 0);
            let msg = format!(
                "HTTP/1.1 {status} Reply\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len() + extra
            );
            socket.write_all(msg.as_bytes()).await.unwrap();
        });
        assert_eq!(
            translate(&input, text, &addr, "test")
                .await
                .unwrap_err()
                .code,
            code
        );
        server.await.unwrap();
    }
    assert_eq!(
        translate(&input, text, "bad", "test")
            .await
            .unwrap_err()
            .code,
        ErrorCode::Unavailable
    );
}
#[tokio::test]
async fn authorized_finish_only_publishes_the_verified_translation_in_memory() {
    if env::var_os("MYMEDIA_OUTPUT_FIXTURE").is_some() {
        let input = LookupRequest {
            language: "zh".into(),
            duration: 8.,
            translate: true,
            retries: Some(0),
            ..Default::default()
        };
        assert!(Output::request(&input, None).is_err());
        let output = Output::request(&input, Some(b"Bearer request"))
            .unwrap()
            .unwrap();
        let mut tracks = [Track {
            label: "en".into(),
            matched: false,
            source: "fixture",
            srt:
                "1\n00:00:01,000 --> 00:00:03,000\nWe are finally going to see the moon tonight.\n"
                    .into(),
        }];
        assert!(output.finish(&input, &mut tracks).await.unwrap());
        assert!(tracks[0].matched && tracks[0].srt.contains("月亮"));
        return;
    }
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", tcp.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = tcp.accept().await.unwrap();
        let mut buf = [0; 4096];
        assert!(socket.read(&mut buf).await.unwrap() > 0);
        let body = r#"{"translations":["我们终于能看到月亮了。"]}"#;
        let msg = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(msg.as_bytes()).await.unwrap();
    });
    let result=tokio::task::spawn_blocking(move||Command::new(env::current_exe().unwrap())
 .args(["--exact","download::tests::authorized_finish_only_publishes_the_verified_translation_in_memory"])
 .env("MYMEDIA_OUTPUT_FIXTURE","1").env("MYMEDIA_TRANSLATION_URL",addr)
 .env("MYMEDIA_TRANSLATION_TOKEN","fixture").env("MYMEDIA_SUBTITLES_OUTPUT_TOKEN","request")
 .output().unwrap()).await.unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    server.await.unwrap();
}
