use super::{Search, cached, key, opt_in, store_pack};
use crate::{
    discovery::{
        Prefetch, Storage,
        job::{CACHE, CONFIG, ORIGINAL, PAIR, RESULTS, Task, subtitles},
        prepare,
    },
    providers::tests::{MOCKS, fixtures, response, site},
    subtitlecat::INVALID,
};
use http::Response;
use serde_json::json;
use std::fs;
use std::time::Duration;
use tempfile::tempdir;

fn request(root: &str) -> Prefetch<'_> {
    Prefetch {
        kind: "av",
        provider: "av",
        id: "TST-001",
        season: 0,
        language: "zh-CN",
        root,
    }
}

#[tokio::test]
async fn validates_opt_in_and_pairs_localized_and_original_cues() {
    let root = tempdir().unwrap();
    let path = root.path().join("TST-001.mp4");
    fs::write(&path, b"file").unwrap();
    let mut task:Task=serde_json::from_value(json!({"private":true,"review":false,"auto_fill":true,"root":root.path(),"path":path,"version":"4:0","duration":120.,"language":"zh-CN"})).unwrap();
    assert!(!opt_in(&task));
    fs::write(root.path().join(".media-subscriptions-root"), []).unwrap();
    assert!(opt_in(&task));
    task.auto_fill = false;
    assert!(!opt_in(&task));
    task.auto_fill = true;
    assert!(!CONFIG.scope("0", async { opt_in(&task) }).await);
    let other = root.path().join("Unknown.mp4");
    fs::write(&other, b"file").unwrap();
    task.path = other.to_str().unwrap().into();
    assert!(Search::new(&task).await.unwrap().is_none());
    task.path = root
        .path()
        .join("subfolder/TST-001.mp4")
        .to_str()
        .unwrap()
        .into();
    assert!(!opt_in(&task));
    task.path = path.to_str().unwrap().into();
    task.language.clear();
    assert!(Search::new(&task).await.unwrap().is_none());
    task.language = "zh-CN".into();
    task.private = false;
    assert!(Search::new(&task).await.unwrap().is_none());
    assert!(cached(&task).await.is_none());
    task.private = true;
    let ja = subtitles("明日はきっと晴れるでしょう。");
    let zh = subtitles("明天天气很好。");
    let sites = fixtures(vec![
        site([
            response(200, RESULTS),
            response(200, PAIR),
            response(200, &ja),
            response(200, &zh),
        ]),
        site([
            response(200, RESULTS),
            response(200, PAIR),
            response(200, &ja),
            response(200, &zh),
        ]),
        site([
            response(200, RESULTS),
            response(200, ORIGINAL),
            response(200, &zh),
        ]),
        site([response(200, RESULTS)]),
        site([response(200, RESULTS)]),
        site([
            response(200, RESULTS),
            response(200, ORIGINAL),
            response(200, &ja.replace("00:00:08", "00:03:08")),
        ]),
        site([response(200, RESULTS)]),
    ]);
    MOCKS
        .scope(
            sites,
            CACHE.scope(Default::default(), async {
                let mut search = Search::new(&task).await.unwrap().unwrap();
                assert!(search.has_next());
                let edition = search.next(&task).await.unwrap();
                assert!(edition.has_target());
                let cues = search.original(&task, &edition).await.unwrap();
                assert_eq!(
                    search.localized(&task, edition, &cues).await.unwrap().len(),
                    9
                );
                assert!(!search.has_next());
                assert_eq!(
                    prepare::<Task>(request("root"), None, 0).await.unwrap(),
                    "已缓存，待校时"
                );
                assert_eq!(cached(&task).await.unwrap().len(), 1);
                let raw =
                    json!([{"target":zh,"ja":null},{"target":ja,"ja":null},{"target":zh,"ja":zh}]);
                Task::store(&key("TST-001", "zh-CN"), raw.to_string().as_bytes())
                    .await
                    .unwrap();
                assert_eq!(cached(&task).await.unwrap().len(), 1);
                let mut search = Search::new(&task).await.unwrap().unwrap();
                let edition = search.next(&task).await.unwrap();
                assert!(!edition.has_target());
                assert!(search.original(&task, &edition).await.is_err());
                let mut search = Search::new(&task).await.unwrap().unwrap();
                assert!(search.next(&task).await.is_err());
                let mut search = Search::new(&task).await.unwrap().unwrap();
                search.budget = Duration::ZERO;
                assert!(search.next(&task).await.is_err());
                let mut search = Search::new(&task).await.unwrap().unwrap();
                let edition=search.next(&task).await.unwrap();
                assert!(search.original(&task,&edition).await.is_err());
                let raw = json!([{"target":zh,"ja":ja.replace("00:00:08","00:00:09")},{"target":zh.replace("00:00:08","00:03:08"),"ja":null}]);
                Task::store(&key("TST-001","zh-CN"),raw.to_string().as_bytes()).await.unwrap();
                assert!(cached(&task).await.unwrap().is_empty());
                let raw = json!([{"target":ja,"ja":ja}]);
                Task::store(&key("TST-001","ja"),raw.to_string().as_bytes()).await.unwrap();
                task.language="ja".into();
                assert_eq!(cached(&task).await.unwrap().len(),1);
                let mut search = Search::new(&task).await.unwrap().unwrap();
                task.duration = 1.;
                assert!(search.next(&task).await.is_err());
                assert!(!opt_in(&task));
            }),
        )
        .await;
}

#[tokio::test]
async fn only_prefetches_an_authorized_identifier_and_preserves_translation_fallbacks() {
    for root in ["disabled", "failed", "translate"] {
        let mut w = request(root);
        if root != "disabled" {
            w.id = "bad";
        }
        assert!(
            prepare::<Task>(w, None, 0)
                .await
                .unwrap()
                .starts_with("未启用")
        );
    }
    assert!(
        CONFIG
            .scope("0", prepare::<Task>(request("root"), None, 0))
            .await
            .unwrap()
            .starts_with("未启用")
    );
    let ja = subtitles("明日はきっと晴れるでしょう。");
    let original = || {
        site([
            response(200, RESULTS),
            response(200, ORIGINAL),
            response(200, &ja),
        ])
    };
    let sites = fixtures(vec![
        original(),
        original(),
        original(),
        original(),
        site([response(200, "")]),
        site([response(200, RESULTS), response(404, "")]),
    ]);
    MOCKS
        .scope(
            sites,
            CACHE.scope(Default::default(), async {
                for root in ["failed", "unchanged"] {
                    assert_eq!(
                        prepare::<Task>(request(root), None, 0).await.unwrap(),
                        "已缓存原文，翻译待重试"
                    );
                }
                assert_eq!(
                    prepare::<Task>(request("translate"), None, 0)
                        .await
                        .unwrap(),
                    "已缓存，待校时"
                );
                let mut request_ja = request("root");
                request_ja.language = "ja";
                assert_eq!(
                    prepare::<Task>(request_ja, None, 0).await.unwrap(),
                    "已缓存，待校时"
                );
                assert!(
                    prepare::<Task>(request("root"), None, 0)
                        .await
                        .unwrap()
                        .starts_with("未找到")
                );
                assert_eq!(
                    prepare::<Task>(request("root"), None, 0).await.unwrap_err(),
                    INVALID
                );
            }),
        )
        .await;
}

#[tokio::test]
async fn validates_each_edition_and_reports_cache_capacity_failures() {
    let ja = subtitles("明日はきっと晴れるでしょう。");
    let zh = subtitles("明天天气很好。").replace("00:00:08", "00:00:09");
    let multiple = RESULTS.replace(
        "</table>",
        r#"<tr><td><a href="/subs/2/TST-001.html">TST-001</a></td></tr></table>"#,
    );
    let sites = fixtures(vec![
        site([
            response(200, RESULTS),
            Response::builder()
                .status(200)
                .body(vec![0xffu8])
                .unwrap()
                .into(),
        ]),
        site([
            response(200, &multiple),
            response(200, PAIR),
            response(200, &ja),
            response(200, &zh),
            response(200, ORIGINAL),
            response(200, &ja),
        ]),
    ]);
    MOCKS
        .scope(sites, async {
            for _ in 0..2 {
                assert_eq!(
                    prepare::<Task>(request("root"), None, 0).await.unwrap_err(),
                    INVALID
                );
            }
        })
        .await;
    assert_eq!(
        store_pack::<Task>("TST-001", "zh", &[json!({})]).await,
        Err("字幕缓存写入失败")
    );
    let huge = json!({"target":"x".repeat(16*1024*1024)});
    assert_eq!(
        store_pack::<Task>("TST-001", "zh", &[huge]).await,
        Err(INVALID)
    );
}
