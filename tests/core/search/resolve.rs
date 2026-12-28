use super::{Resolver, named, resolve, resolve_from, target_labels};
use crate::{
    Cue, Work,
    discovery::archive::Metadata,
    discovery::job::{ORIGINAL, PAIR, RESULTS, Task, subtitles},
    providers::{
        Source, sources,
        tests::{MOCKS, fixtures, response, site},
    },
    search::{Candidate, Fingerprints, Host, Scope},
};
use serde_json::json;
use std::{fs, time::Duration};
use tempfile::tempdir;

#[derive(Default)]
struct Session(Vec<&'static str>);

impl Host for Session {
    type Track = String;
    fn remote(&self) -> bool {
        true
    }
    async fn archive_metadata(&mut self, _: bool) -> Work<Option<Metadata>> {
        panic!("unexpected request for a public archive identity")
    }
    async fn lookup(&mut self, _: Fingerprints, _: bool) -> Work<Vec<Candidate>> {
        self.0.push("lookup");
        Ok(vec![Candidate {
            label: "en".into(),
            matched: true,
            source: "public".into(),
            cues: vec![Cue {
                start: 0,
                end: 1000,
                text: "Valid".into(),
            }],
        }])
    }
    async fn stage(&mut self, stage: &'static str) -> Work<()> {
        self.0.push(stage);
        Ok(())
    }
    async fn verify(&mut self, c: Candidate, by_title: bool) -> Work<Option<String>> {
        assert!(!by_title);
        Ok((c.cues[0].text == "Valid").then_some(c.label))
    }
    fn skip(&mut self, reason: &'static str) {
        self.0.push(reason)
    }
}
impl Resolver for Session {
    type Check = ();
    async fn can_verify_japanese(&mut self) -> bool {
        true
    }
    async fn inspect_private(&mut self, _: bool, _: &[Cue]) -> Work<Option<()>> {
        Ok(Some(()))
    }
    fn accepts(&mut self, _: bool) -> bool {
        true
    }
    fn track(cues: Vec<Cue>, _: (), _: bool) -> String {
        cues[0].text.clone()
    }
}

#[tokio::test]
async fn tries_local_aliases_in_order_and_preserves_verified_fallback() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let video = root.join("a.mkv");
    fs::write(&video, "test").unwrap();
    let t:Task=serde_json::from_value(json!({"kind":"movie","review":false,"private":true,"auto_fill":false,"language":"zh-HK","duration":120.0,"version":"4:0","path":video,"root":root})).unwrap();
    let mut host = Session::default();
    let mut sources = [Source::Inbox(None), Source::Inbox(Some(root.clone()))];
    let labels = target_labels("zh-HK");
    assert_eq!(&labels[..2], &["zh-Hant", "zh-HK"]);
    assert_eq!(target_labels("en"), ["en"]);
    let write = |tag: &str, text: &str| {
        fs::write(
            root.join(format!("a.mkv.{tag}.srt")),
            format!("1\n00:00:00,100 --> 00:00:01,000\n{text}"),
        )
        .unwrap()
    };
    write("zh-Hant", "Invalid");
    write("zh-HK", "");
    write("zh-CN", "Valid");
    assert_eq!(
        named(&t, &labels, true, &mut sources, &mut host)
            .await
            .unwrap()
            .unwrap(),
        "zh-CN"
    );
    assert_eq!(host.0.len(), 1);
    let result = resolve(&t, true, Scope::HaveFallback, Some("en".into()), &mut host)
        .await
        .unwrap();
    assert_eq!(result, Some(("en".into(), "字幕翻译".into())));
    for scope in [Scope::TargetOnly, Scope::IncludeForeign] {
        assert!(
            resolve(&t, true, scope, None, &mut host)
                .await
                .unwrap()
                .is_none()
        );
    }
    assert!(!host.0.contains(&"lookup"));
    let inbox = || vec![Source::Inbox(Some(root.clone()))];
    let run = resolve_from(&t, false, Scope::IncludeForeign, None, &mut host, inbox())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.0, "zh-CN");
    fs::remove_file(root.join("a.mkv.zh-CN.srt")).unwrap();
    write("en", "Valid");
    let run = resolve_from(&t, false, Scope::IncludeForeign, None, &mut host, inbox())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.0, "en");
    fs::remove_file(video).unwrap();
    assert_eq!(
        named(&t, &labels, true, &mut sources, &mut host).await,
        Err("文件已变化")
    );
}

#[tokio::test]
async fn accepts_fingerprint_then_handles_private_original_with_or_without_translation() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let video = root.join("TST-001.mp4");
    fs::write(&video, vec![1u8; 262144]).unwrap();
    fs::write(root.join(".media-subscriptions-root"), []).unwrap();
    let mut t:Task=serde_json::from_value(json!({"kind":"movie","review":false,"private":false,"auto_fill":true,"language":"zh-CN","duration":120.0,"version":"262144:0","path":video,"root":root})).unwrap();
    let mut host = Session::default();
    let mirrors = sources(
        None,
        Some("http://127.0.0.1:0"),
        None,
        Duration::from_millis(10),
    );
    let public = resolve_from(&t, false, Scope::TargetOnly, None, &mut host, mirrors)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(public.1, "public");
    assert!(host.0.contains(&"下载并验收同名字幕"));
    t.private = true;
    let ja = "明日はきっと晴れるでしょう。";
    let zh = "明天天气很好。";
    let fixtures = fixtures(vec![
        site([
            response(200, RESULTS),
            response(200, ORIGINAL),
            response(200, &subtitles(ja)),
        ]),
        site([
            response(200, RESULTS),
            response(200, PAIR),
            response(200, &subtitles(ja)),
            response(200, &subtitles(zh)),
        ]),
    ]);
    MOCKS
        .scope(fixtures, async {
            for (text, source) in [(ja, "按番号下载日语字幕并翻译"), (zh, "按番号下载匹配字幕")]
            {
                let private =
                    resolve_from(&t, false, Scope::IncludeForeign, None, &mut host, vec![])
                        .await
                        .unwrap()
                        .unwrap();
                assert_eq!(private, (text.into(), source.into()));
            }
        })
        .await;
    assert_eq!(host.0.iter().filter(|s| **s == "lookup").count(), 1);
}
