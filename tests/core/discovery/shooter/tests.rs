use super::{BLOCK, Search, convert, decode, hash, parse, valid_hash};
use crate::Work;
use crate::discovery::{
    Job,
    job::{Task, version},
};
use crate::{
    providers::tests::{MOCKS, fixtures, response, site},
    shooter::{API, Ticket},
};
use encoding_rs::GB18030;
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs, os::unix::fs::symlink};
use tempfile::tempdir;
use tokio::process::Command;

async fn fingerprint(path: &Path, expected: &str) -> Work<Option<String>> {
    super::fingerprint(path, expected, version).await
}

#[tokio::test]
async fn hashes_splayer_blocks_in_order_and_never_sends_a_path() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("Private name.mp4");
    let bytes: Vec<_> = (0..65_537).map(|n| (n % 251) as u8).collect();
    fs::write(&path, &bytes).unwrap();
    let expected = version(&path.metadata().unwrap());
    let hash = fingerprint(&path, &expected).await.unwrap().unwrap();
    // Size % 3 == 2. Dividing after doubling would shift block two by one byte.
    assert_eq!(
        hash,
        concat!(
            "c67faf40372a3d42b00e265e0f6b36a9;41d7a0fdf11e081cbc580df3730783d8;",
            "e1a844c3df5202aa4433a5e43a74277e;71ce430cdf6c1866c4c6d41d20c0268d"
        )
    );
    assert!(
        fingerprint(directory.path(), &expected)
            .await
            .unwrap()
            .is_none()
    );
    let link = directory.path().join("link.mp4");
    symlink(&path, &link).unwrap();
    assert!(fingerprint(&link, &expected).await.is_err());
    fs::write(&path, vec![0; (BLOCK * 3) as usize]).unwrap();
    assert!(fingerprint(&path, &expected).await.unwrap().is_none());
    fs::write(&path, &bytes[..8192]).unwrap();
    let short = version(&path.metadata().unwrap());
    assert_eq!(
        fingerprint(&path, &short).await.unwrap().unwrap(),
        concat!(
            "c67faf40372a3d42b00e265e0f6b36a9;b389aaf0baa4448238218594f22cbed1;",
            "75b45dcc8f1774f28a7919b89c653ff6;a0c16616c91907bd14e999986cf822d5"
        )
    );
    fs::write(&path, vec![0; (BLOCK * 2 - 1) as usize]).unwrap();
    assert!(
        fingerprint(&path, &version(&path.metadata().unwrap()))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn accepts_legacy_chinese_encodings_and_applies_only_valid_signed_delays() {
    let text = "1\r\n00:00:01,000 --> 00:00:03,000\r\n今天是晴天。\r\n";
    let utf16: Vec<_> = [0xff, 0xfe]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    let (gb, _, _) = GB18030.encode(text);
    for data in [utf16.as_slice(), gb.as_ref(), text.as_bytes()] {
        let cues = parse(data, false, 500, 4., "zh").await.unwrap();
        assert_eq!((cues[0].start, cues[0].end), (1500, 3500));
        assert_eq!(cues[0].text, "今天是晴天。");
    }
    let bytes = text.as_bytes();
    let cues = parse(bytes, false, -1000, 4., "zh").await.unwrap();
    assert_eq!((cues[0].start, cues[0].end), (0, 2000));
    for delay in [-1001, 1251, i32::MAX] {
        assert!(parse(bytes, false, delay, 4., "zh").await.is_err());
    }
    assert!(parse(bytes, false, 0, 4., "en").await.is_err());
    assert!(decode(&[0xff, 0xfe, 1]).is_err());
    assert!(decode(b"binary\0payload").is_err());
}

#[tokio::test]
async fn normalizes_bilingual_breaks_without_discarding_malformed_times_or_missing_dialogue() {
    let text = concat!(
        "1\r00:00:01,000 --> 00:00:02,000\r今天是晴天。\r\rSunny today.\r\r",
        "2\r00:00:03,000 --> 00:00:04,000\r \r明天见。\rSee you tomorrow.\r"
    );
    let cues = parse(text.as_bytes(), false, 0, 4., "zh").await.unwrap();
    assert_eq!(cues.len(), 2);
    assert_eq!(cues[0].text, "今天是晴天。 Sunny today.");
    assert_eq!(cues[1].text, "明天见。 See you tomorrow.");
    for invalid in [
        text.replace("00:00:03,000", "00:00:00,900"),
        text.replace("00:00:04,000", "00:00:03,000"),
        text.replace("今天是晴天。\r\rSunny today.", ""),
        text.replace("明天见。", ""),
    ] {
        assert!(parse(invalid.as_bytes(), false, 0, 4., "zh").await.is_err());
    }
}

#[tokio::test]
async fn isolates_private_and_stale_files_and_pipes_only_ass_to_ffmpeg() {
    let isolated = tempdir().unwrap();
    for (directory, private) in [
        (".PrIvAtE-video", false),
        ("movies", true),
        ("ordinary", false),
    ] {
        let root = isolated.path().join(directory);
        fs::create_dir(&root).unwrap();
        let marker = root.join(".media-subscriptions-root");
        fs::write(&marker, b"").unwrap();
        let path = root.join("fixture.mp4");
        fs::write(&path, vec![0; 65_537]).unwrap();
        let mut task: Task = serde_json::from_value(json!({
            "file_id":"fixture", "private":private, "auto_fill":true, "review":false,
            "language":"zh-TW","root":root,"path":path,"duration":60.0,"lease":"",
            "version":format!("{}:0",version(&path.metadata().unwrap())),
        }))
        .unwrap();
        assert!(task.valid());
        let search = Search::new(&task, true).await.unwrap();
        if private {
            assert!(search.is_none());
            continue;
        }
        let mut search = search.unwrap();
        assert!(search.current(&task));
        task.auto_fill = false;
        task.version = "65537".into();
        assert!(!search.current(&task));
        assert!(hash(&task).await.unwrap().is_none());
        task.version = "65537:0".into();
        task.language.clear();
        assert!(Search::new(&task, true).await.unwrap().is_none());
        task.language = "zh-TW".into();
        task.auto_fill = true;
        fs::remove_file(&marker).unwrap();
        assert!(!search.current(&task));
        fs::write(&marker, b"").unwrap();
        task.review = true;
        assert!(!search.current(&task));
        task.review = false;
        task.language = "en".into();
        assert!(!search.current(&task));
        task.language = "zh-TW".into();
        task.private = true;
        assert!(search.next_for(&task).await.is_none());
        assert!(search.remaining.is_zero());
        task.private = false;
        fs::write(&path, b"changed").unwrap();
        assert!(!search.current(&task));
        assert!(Search::new(&task, true).await.unwrap().is_none());
    }
    let ass = concat!(
        "[Script Info]\nScriptType: v4.00+\n[Events]\n",
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        "Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,今天天气真好。\n"
    );
    let cues = parse(ass.as_bytes(), true, 250, 4., "zh").await.unwrap();
    assert_eq!(cues.len(), 1);
    assert_eq!((cues[0].start, cues[0].end), (1250, 3250));
    assert!(cues[0].text.contains("今天天气真好"));
    assert!(parse(b"not an ASS file", true, 0, 4., "zh").await.is_err());
}

#[tokio::test]
async fn handles_converter_startup_exit_and_output_limit_errors() {
    assert!(
        convert(Command::new("/does/not/exist"), "", 1)
            .await
            .is_err()
    );
    assert!(convert(Command::new("false"), "", 1).await.is_err());
    assert!(convert(Command::new("cat"), "test", 1).await.is_err());
}

#[tokio::test]
async fn rechecks_permission_at_lookup_download_and_before_returning_dialogue() {
    let hash = vec!["a".repeat(32); 4].join(";");
    assert!(!valid_hash(&hash.replacen("a", "?", 1)));
    assert!(!valid_hash(&hash.replacen("a;", ";a", 1)));
    assert!(!valid_hash(&"a".repeat(131)));
    assert!(Search::from_hash(String::new(), "en", false).is_err());
    let text = "1\n00:00:01,000 --> 00:00:02,000\n今天天气真好。\n";
    let sites = fixtures(vec![
        site([]),
        site([]),
        site([response(200, text)]),
        site([]),
    ]);
    MOCKS
        .scope(sites, async {
            let search = || Search::from_hash(hash.clone(), "en", false).unwrap();
            let mut s = search();
            let count = AtomicUsize::new(0);
            assert!(
                s.next(3., &|| count.fetch_add(1, Ordering::Relaxed) == 0)
                    .await
                    .is_none()
            );
            assert!(s.next(3., &|| true).await.is_none());
            for allowed in [1, 2] {
                let mut s = search();
                s.tickets.push_back(Ticket {
                    url: API.parse().unwrap(),
                    delay: 0,
                    styled: false,
                });
                s.label = "zh";
                let count = AtomicUsize::new(0);
                assert!(
                    s.next(3., &|| count.fetch_add(1, Ordering::Relaxed) < allowed)
                        .await
                        .is_none()
                );
                assert_eq!(count.into_inner(), allowed + 1);
            }
            let mut s = search();
            s.downloads = 0;
            assert!(s.next(3., &|| true).await.is_none());
        })
        .await;
}
