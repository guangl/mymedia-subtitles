use super::{Query, relative};
use crate::providers::{
    Pacing, Sources, UNAVAILABLE, job_sources,
    tests::{MOCKS, fixtures, response, site},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::Url;
use serde_json::json;
use std::{env, path::Path, process::Command, sync::Arc, thread};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[tokio::test]
async fn accepts_only_scoped_material_operations() {
    assert!(relative("https://example.org:443", "/a").is_err());
    for bad in [
        "missing-slash",
        "//host",
        "/x#fragment",
        &format!("/{}", "a".repeat(8192)),
    ] {
        assert!(Query::Archive(bad.into()).load().await.is_err());
    }
    for path in ["/download/a.zip", "/other"] {
        assert!(Query::Archive(path.into()).load().await.is_err());
    }
    assert!(Query::Private("/other".into()).load().await.is_err());
    for name in ["demo.txt", "a/b.srt", "a\nb.srt", &"y".repeat(513)] {
        assert!(Query::Mirror(0, name.into()).load().await.is_err());
    }
    for link in [
        "https://archive.org/advancedsearch.php?q=a",
        "https://archive.org/metadata/item",
        "https://archive.org/download/item/one.srt",
        "https://www.subtitlecat.com/index.php?search=title",
        "https://www.subtitlecat.com/subs/1/title.srt",
    ] {
        let q = Query::from_url(&Url::parse(link).unwrap()).unwrap();
        let mock = fixtures(vec![site([response(200, "one")])]);
        assert_eq!(MOCKS.scope(mock, q.load()).await.unwrap().unwrap(), b"one");
    }
}

tokio::task_local! { static ADDRESS: String; }
fn peer() -> Option<(String, String)> {
    Some((ADDRESS.with(Clone::clone), "material-test-token".into()))
}

#[tokio::test]
async fn material_client_bounds_mirrors_and_handles_peer_errors() {
    const FLAG: &str = "MYMEDIA_SUBTITLE_MIRROR_ENABLED";
    if env::var_os("MYMEDIA_TEST_PEER_MIRROR").is_none() {
        for (flag, fallback) in [("0", "0"), ("1", "0"), ("0", "1")] {
            let result = Command::new(env::current_exe().unwrap())
                .args(["--exact", thread::current().name().unwrap()])
                .env(FLAG, flag)
                .env("MYMEDIA_SUBTITLE_FALLBACK_ENABLED", fallback)
                .env("MYMEDIA_SUBTITLE_MIRROR", "http://127.0.0.1:1")
                .env_remove("MYMEDIA_SUBTITLE_FALLBACK_MIRRORS")
                .env("MYMEDIA_TEST_PEER_MIRROR", "1")
                .env_remove("MYMEDIA_SUBTITLE_INBOX")
                .output()
                .unwrap();
            assert!(
                result.status.success()
                    && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
                "{result:?}"
            );
        }
        return;
    }
    assert_eq!(Query::Mirrors.load().await, Ok(Some(vec![1])));
    for (status, expected) in [
        (200, Ok(true)),
        (404, Ok(false)),
        (503, Err(UNAVAILABLE)),
        (429, Err(super::BLOCKED)),
    ] {
        let mock = fixtures(vec![site([response(
            status,
            "1\n00:00:01,000 --> 00:00:02,000\nHello world\n",
        )])]);
        let result = MOCKS
            .scope(mock, Query::Mirror(0, "one.srt".into()).load())
            .await;
        assert_eq!(result.map(|data| data.is_some()), expected);
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let verify = async {
        let pacing = Arc::new(Pacing::default().with_peer(peer));
        assert!(job_sources(false, pacing.clone()).await.is_empty());
        if env::var(FLAG).unwrap() == "0"
            && env::var("MYMEDIA_SUBTITLE_FALLBACK_ENABLED").unwrap() == "0"
        {
            assert!(job_sources(true, pacing).await.is_empty());
            return;
        }
        let mock = tokio::spawn(async move {
            let srt = b"1\n00:00:01,000 --> 00:00:02,000\nHello world\n";
            for (status, data) in [
                (200, &[4][..]),
                (200, &[1][..]),
                (404, b""),
                (200, srt),
                (429, b""),
                (200, b"one"),
            ] {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let headers = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                assert!(headers.contains("authorization: bearer material-test-token"));
                assert!(
                    headers.starts_with("post /mymedia.subtitles.v1.subtitlesservice/material ")
                );
                let payload = json!({"data":STANDARD.encode(data)}).to_string();
                let reply = format!(
                    "HTTP/1.1 {status} Response\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{payload}",
                    payload.len()
                );
                sock.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        assert!(job_sources(true, pacing.clone()).await.is_empty());
        let mut sources = job_sources(true, pacing.clone()).await;
        assert_eq!(sources.len(), 1);
        let s = &mut sources[0];
        let video = Path::new("film.mkv");
        assert!(s.available() && s.remote());
        assert!(s.read(video, "en").await.unwrap().is_none());
        assert_eq!(s.read(video, "en").await.unwrap().unwrap().len(), 1);
        assert!(s.read(video, "en").await.is_err());
        assert!(!s.available());
        let client = Sources::new().unwrap().with_pacing(pacing);
        let get = |url: &str| client.http.get(url);
        assert!(client.send(get("bad")).await.is_err());
        assert!(client.send(get("https://other.invalid/")).await.is_err());
        let r = client
            .send(get("https://archive.org/metadata/test"))
            .await
            .unwrap();
        assert_eq!(r.text().await.unwrap(), "one");
        mock.await.unwrap();
        assert_eq!(
            client
                .send(get("https://archive.org/metadata/offline"))
                .await
                .unwrap_err(),
            UNAVAILABLE
        );
    };
    ADDRESS.scope(base, verify).await;
}
