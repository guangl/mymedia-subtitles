use super::private_release;
use crate::{
    Cue, Work,
    discovery::archive::Metadata,
    discovery::{
        Storage,
        job::{CACHE, ORIGINAL, PAIR, RESULTS, Task, subtitles},
    },
    providers::tests::{MOCKS, fixtures, response, site},
    search::{Candidate, Fingerprints, Host, Resolver},
};
use serde_json::json;
use std::fs;
use tempfile::{TempDir, tempdir};

#[derive(Default)]
struct Checks {
    unavailable: bool,
    reject: bool,
    foreign: bool,
    originals: Vec<bool>,
    errors: Vec<&'static str>,
}

impl Host for Checks {
    type Track = String;
    fn remote(&self) -> bool {
        false
    }
    async fn archive_metadata(&mut self, _: bool) -> Work<Option<Metadata>> {
        panic!("unexpected request for a public archive identity")
    }
    async fn lookup(&mut self, _: Fingerprints, _: bool) -> Work<Vec<Candidate>> {
        panic!("unexpected public provider")
    }
    async fn verify(&mut self, _: Candidate, _: bool) -> Work<Option<String>> {
        panic!("unexpected public provider")
    }
    async fn stage(&mut self, stage: &'static str) -> Work<()> {
        assert!(!stage.is_empty());
        Ok(())
    }
    fn skip(&mut self, reason: &'static str) {
        self.errors.push(reason);
    }
}

impl Resolver for Checks {
    type Check = ();
    async fn can_verify_japanese(&mut self) -> bool {
        !self.unavailable
    }
    async fn inspect_private(&mut self, original: bool, cues: &[Cue]) -> Work<Option<()>> {
        assert!(!cues.is_empty());
        self.originals.push(original);
        Ok((!self.reject).then_some(()))
    }
    fn accepts(&mut self, matched: bool) -> bool {
        matched || self.foreign
    }
    fn track(cues: Vec<Cue>, _: (), _: bool) -> String {
        cues[0].text.clone()
    }
}

fn job() -> (TempDir, Task) {
    let root = tempdir().unwrap();
    let path = root.path().join("TST-001.mp4");
    fs::write(&path, b"file").unwrap();
    fs::write(root.path().join(".media-subscriptions-root"), []).unwrap();
    let task=serde_json::from_value(json!({"private":true,"review":false,"auto_fill":true,"root":root.path(),"path":path,"version":"4:0","duration":120.,"language":"zh-CN"})).unwrap();
    (root, task)
}

const JA: &str = "明日はきっと晴れるでしょう。";
const ZH: &str = "明天天气很好。";

#[tokio::test]
async fn verifies_cached_originals_or_translations_before_accepting_them() {
    let (_dir, mut task) = job();
    let mut checks = Checks::default();
    task.auto_fill = false;
    assert!(private_release(&task, &mut checks).await.unwrap().is_none());
    task.auto_fill = true;
    checks.unavailable = true;
    assert!(private_release(&task, &mut checks).await.unwrap().is_none());
    checks.unavailable = false;
    task.language.clear();
    assert!(private_release(&task, &mut checks).await.unwrap().is_none());
    task.language = "zh-CN".into();
    MOCKS
        .scope(
            fixtures(vec![site([])]),
            CACHE.scope(Default::default(), async {
                for ja in [Some(subtitles(JA)), None] {
                    let pack = json!([{"ja":ja,"target":subtitles(ZH)}]);
                    Task::store("subtitlecat:TST-001:zh-CN", pack.to_string().as_bytes())
                        .await
                        .unwrap();
                    assert_eq!(
                        private_release(&task, &mut checks).await.unwrap(),
                        Some((ZH.into(), true))
                    );
                }
                checks.reject = true;
                assert!(private_release(&task, &mut checks).await.unwrap().is_none());
                assert_eq!(checks.originals, [true, false, false]);
                assert_eq!(checks.errors.len(), 1);
            }),
        )
        .await;
}

#[tokio::test]
async fn skips_failed_editions_and_keeps_only_verified_originals_as_fallbacks() {
    let (_dir, mut task) = job();
    let mut checks = Checks::default();
    let ja = subtitles(JA);
    let zh = subtitles(ZH);
    let multiple = RESULTS.replace(
        "</table>",
        r#"<tr><td><a href="/subs/2/TST-001.html">TST-001</a></td></tr></table>"#,
    );
    let original = || {
        site([
            response(200, RESULTS),
            response(200, ORIGINAL),
            response(200, &ja),
        ])
    };
    let pair = |target: &str| {
        site([
            response(200, RESULTS),
            response(200, PAIR),
            response(200, &ja),
            response(200, target),
        ])
    };
    let sites = fixtures(vec![
        site([response(200, RESULTS)]),
        site([response(200, RESULTS), response(200, PAIR)]),
        original(),
        pair(&zh),
        pair("invalid"),
        pair(&zh),
        site([
            response(200, &multiple),
            response(200, ORIGINAL),
            response(200, &ja),
            response(200, ORIGINAL),
            response(200, &ja),
        ]),
        original(),
    ]);
    MOCKS
        .scope(sites, async {
            for _ in 0..3 {
                assert!(private_release(&task, &mut checks).await.unwrap().is_none());
            }
            assert_eq!(checks.errors.len(), 2);
            checks.reject = true;
            assert!(private_release(&task, &mut checks).await.unwrap().is_none());
            checks.reject = false;
            assert!(private_release(&task, &mut checks).await.unwrap().is_none());
            assert_eq!(
                private_release(&task, &mut checks).await.unwrap(),
                Some((ZH.into(), true))
            );
            checks.foreign = true;
            assert_eq!(
                private_release(&task, &mut checks).await.unwrap(),
                Some((JA.into(), false))
            );
            task.language = "ja".into();
            checks.foreign = false;
            assert_eq!(
                private_release(&task, &mut checks).await.unwrap(),
                Some((JA.into(), true))
            );
        })
        .await;
}
