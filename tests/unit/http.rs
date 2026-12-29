use super::{
    rpc::{lookup_error, track},
    serve,
};
use axum::serve::Listener;
use connectrpc::ErrorCode;
use std::{io, time::Duration};
use subtitle_core::providers::{Track, UNAVAILABLE};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex},
    sync::{mpsc, oneshot},
    time::timeout,
};

struct Connections(mpsc::Receiver<DuplexStream>);

impl Listener for Connections {
    type Io = DuplexStream;
    type Addr = &'static str;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        (self.0.recv().await.unwrap(), "client")
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        Ok("memory")
    }
}

#[tokio::test]
async fn render_contract() {
    let (tx, rx) = mpsc::channel(1);
    let (stop, done) = oneshot::channel();
    let server = tokio::spawn(serve(Ok(Connections(rx)), async move {
        done.await.unwrap();
        Ok(())
    }));
    let good = r#"{"srt":"1\n00:00:01,000 --> 00:00:02,000\nHello","duration":4}"#;
    let bad = r#"{"srt":"x","duration":4}"#;
    let timeline = r#"{"cues":[{"startMs":"1000","endMs":"2000","text":"Hello"}],"duration":4,"offsetMs":"-500"}"#;
    let mixed = r#"{"srt":"x","cues":[{"text":"Hello"}],"duration":4}"#;
    let invalid = r#"{"cues":[{"startMs":"2000","endMs":"1000","text":"Hello"}],"duration":4}"#;
    let hash = vec!["0".repeat(32); 4].join(";");
    let lookup = format!(r#"{{"shooterHash":"{hash}","language":"fr","duration":10}}"#);
    let malformed = r#"{"opensubtitlesHash":"/my/path","duration":10,"language":"en"}"#;
    for (method, body, status, fragment) in [
        ("Lookup", lookup.as_str(), 200, "{}"),
        ("Lookup", malformed, 400, "invalid_argument"),
        (
            "Lookup",
            r#"{"destination":"test.srt"}"#,
            400,
            "invalid_argument",
        ),
        ("Lookup", r#"{"translate":true}"#, 400, "invalid_argument"),
        ("Lookup", r#"{"retries":0}"#, 400, "invalid_argument"),
        ("Render", timeline, 200, "00:00:00,500 --> 00:00:01,500"),
        ("Render", mixed, 400, "invalid_argument"),
        ("Render", invalid, 400, "invalid_argument"),
        ("Render", good, 200, r#""count":1"#),
        ("Render", bad, 400, "invalid_argument"),
        ("Render", good, 200, r#""count":1"#),
    ] {
        let (mut client, socket) = duplex(8192);
        tx.send(socket).await.unwrap();
        let request = format!(
            "POST /mymedia.subtitles.v1.SubtitlesService/{method} HTTP/1.1\r\nHost: localhost\r\nConnect-Protocol-Version: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        client.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        timeout(Duration::from_secs(5), client.read_to_string(&mut response))
            .await
            .unwrap()
            .unwrap();
        assert!(
            response.starts_with(&format!("HTTP/1.1 {status} ")),
            "{response}"
        );
        assert!(response.contains(fragment), "{response}");
    }
    stop.send(()).unwrap();
    timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[test]
fn maps_only_validated_cues_and_provider_status() {
    let row = track(Track {
        label: "en".into(),
        matched: true,
        srt: "srt".into(),
        source: "fixture",
    });
    assert_eq!(row.srt, "srt");
    assert_eq!(row.label, "en");
    assert_eq!(row.source, "fixture");
    assert!(row.matched);
    assert_eq!(lookup_error(UNAVAILABLE).code, ErrorCode::Unavailable);
    assert_eq!(lookup_error("invalid").code, ErrorCode::InvalidArgument);
}
