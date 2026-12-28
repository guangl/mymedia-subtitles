use super::open::fingerprint;
use super::{UNAVAILABLE, local, named_sources, sources, target_language};
use crate::opensubtitles::{candidates, trusted};
use reqwest::Url;
use serde_json::json;
use std::{fs, io::Write, path::Path, time::Duration};
use tempfile::{NamedTempFile, tempdir};
use tokio::{io::AsyncReadExt, net::TcpListener, time::timeout};

#[test]
fn keeps_the_bridge_compatible_while_preserving_regional_targets() {
    for (locale, target) in [
        ("zh-CN", "zh"),
        ("zh-HK", "zh-HK"),
        ("zh-Hant", "zh-TW"),
        ("en-GB", "en-GB"),
        ("ja-JP", "ja-JP"),
        ("../en", ""),
    ] {
        assert_eq!(target_language(locale), target);
    }
}

#[test]
fn keeps_independent_verified_subtitle_candidates_in_language_order() {
    let item = |id, label| {
        json!({"attributes":{
            "language": label, "moviehash_match":true, "files":[{"file_id":id}]
        }})
    };
    let mut reply = json!({"data":[
        item(1,"ja"), item(2,"en"), item(2,"en"), item(3,"en-GB"),
        item(4,"en"), item(5,"en"), item(6,"en"), item(7,"en"), item(8,"en"),
        item(0,"en"), item(9,"../en"), item(10,"en")
    ]});
    for (index, flag) in [
        (4, "machine_translated"),
        (5, "foreign_parts_only"),
        (6, "ai_translated"),
    ] {
        reply["data"][index]["attributes"][flag] = json!(true);
    }
    reply["data"][7]["attributes"]["moviehash_match"] = json!(false);
    reply["data"][8]["attributes"]["files"] = json!([{"file_id":8},{"file_id":1}]);
    let ids = |allow| {
        candidates(&reply, "en-GB", allow)
            .into_iter()
            .map(|c| c.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(true), [3, 2, 10]);
    assert_eq!(ids(false), [3, 2, 10]);
    reply["data"][11]["attributes"]["language"] = json!("fr");
    let choices = candidates(&reply, "en-GB", true);
    assert_eq!(choices.iter().map(|c| c.id).collect::<Vec<_>>(), [3, 2, 1]);
    assert!(!choices[2].matched);
    assert_eq!(candidates(&reply, "en-GB", false).len(), 2);
    for url in [
        "https://opensubtitles.org.evil.test/path",
        "https://u:p@dl.opensubtitles.org/path",
        "https://dl.opensubtitles.org:8080/path",
    ] {
        assert!(!trusted(&Url::parse(url).unwrap()));
    }
    assert!(!named_sources(false).iter().any(|source| source.remote()));
}

#[tokio::test]
async fn a_stalled_mirror_leaves_other_inbox_candidates_available() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/captions", listener.local_addr().unwrap());
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let video = Path::new("/should/not/be/sent/Example.mkv");
    fs::write(
        root.join("Example.mkv.ja.srt"),
        "1\n00:00:01,000 --> 00:00:02,000\nこんにちは\n",
    )
    .unwrap();
    let mut entries = sources(
        Some(root),
        Some(&base),
        Some(&format!(
            "{base}/ ftp://invalid.test https://user:pw@wrong.test {base}/alt"
        )),
        Duration::from_millis(800),
    );
    assert_eq!(entries.len(), 3);
    let stall = async {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut data = [0; 1024];
        let n = socket.read(&mut data).await.unwrap();
        let request = std::str::from_utf8(&data[..n]).unwrap();
        assert!(request.starts_with("GET /captions/Example.mkv.en.srt HTTP/1.1"));
        assert!(!request.contains("should/not/be/sent"));
        // Hold the socket open without sending any bytes.
        socket
    };
    let (result, socket) = tokio::join!(
        entries[1].read(video, "en"),
        timeout(Duration::from_secs(3), stall)
    );
    drop(socket.unwrap());
    assert!(matches!(result, Err(UNAVAILABLE)));
    assert!(!entries[1].available());
    assert!(entries[2].available());
    assert!(entries[0].read(video, "../en").await.is_err());
    let cues = entries[0].read(video, "ja").await.unwrap().unwrap();
    assert_eq!(cues[0].text, "こんにちは");
}

#[tokio::test]
async fn matches_only_exact_single_file_subtitles() {
    let mut file = NamedTempFile::new().unwrap();
    assert!(fingerprint(file.path()).await.unwrap().is_none());
    let mut data = vec![0; 196608];
    data[0] = 3;
    data[65536] = 55;
    data[196600] = 4;
    file.write_all(&data).unwrap();
    assert_eq!(
        fingerprint(file.path()).await.unwrap(),
        Some(("0000000000030007".into(), 196608))
    );
}

#[tokio::test]
async fn validates_local_subtitle_paths_and_rejects_stale_inboxes() {
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let track = root.join("movie.en.srt");
    fs::write(&track, "example").unwrap();
    assert_eq!(local(&track).await.unwrap(), b"example");
    assert!(local(&root).await.is_err());
    let link = root.join("alias");
    std::os::unix::fs::symlink(&track, &link).unwrap();
    assert!(local(&link).await.is_err());
    assert!(fingerprint(&link).await.is_err());
    fs::write(&track, vec![0; 4 * 1024 * 1024 + 1]).unwrap();
    assert!(local(&track).await.is_err());
    let mut entries = sources(Some(root), None, None, Duration::ZERO);
    let inbox = &mut entries[0];
    assert!(inbox.available());
    assert!(!inbox.remote());
    assert!(
        inbox
            .read(Path::new("movie"), "ja")
            .await
            .unwrap()
            .is_none()
    );
    assert!(inbox.read(Path::new("movie"), "").await.is_err());
    let mut broken = sources(Some(track), None, None, Duration::ZERO);
    assert_eq!(
        broken[0].read(Path::new("movie"), "ja").await.err(),
        Some(UNAVAILABLE)
    );
    assert!(!broken[0].available());
    assert!(
        broken[0]
            .read(Path::new("movie"), "ja")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        named_sources(true)
            .iter()
            .filter(|source| source.remote())
            .count()
            <= 3
    );
    assert_eq!(target_language("es-419"), "");
    assert_eq!(target_language("fre-FR"), "fr");
    assert_eq!(target_language("en-12"), "");
    assert_eq!(target_language("en-abc"), "");
    assert_eq!(target_language("en"), "en");
    assert_eq!(target_language("en-Latn"), "en");
}
