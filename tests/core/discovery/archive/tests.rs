use super::{MAX_ITEMS, Metadata, Search, http::Access, identity::Release, public};
use crate::discovery::{
    Job,
    job::{Task, version},
};

use serde_json::{Value, json};
use std::{env, fs};

use crate::{
    discovery::{
        Prefetch,
        job::{CACHE, CONFIG},
        prepare,
    },
    providers::{
        UNAVAILABLE,
        tests::{MOCKS, fixtures, response, site},
    },
    subtitle_text,
};
use md5::{Digest, Md5};
use tempfile::tempdir;

fn task() -> Task {
    serde_json::from_value(json!({
        "kind":"movie",
        "path":"/not-shared/my.copy.mkv", "root":"/not-shared",
        "version":"local-version", "lease":"local-lease", "file_id":"local-id",
        "language":"zh-CN", "review":false, "auto_fill":false, "duration":3600.0
    }))
    .unwrap()
}

fn metadata() -> Metadata {
    Metadata {
        kind: "movie".into(),
        provider: "wikidata".into(),
        external_id: "Q123".into(),
        series: "青鸟远行".into(),
        original: String::new(),
        year: 1985,
        season: 0,
        episode: 0,
        guard: "verified item".into(),
    }
}

#[test]
fn rejects_missing_guards_and_invalid_source_ids() {
    let mut row = metadata();
    row.external_id = "invalid".into();
    assert!(Release::new(&row).is_none());
    row.external_id = "Q123".into();
    row.guard.clear();
    assert!(Release::new(&row).is_none());
}

fn item() -> Value {
    json!({
        "identifier":"blue_bird", "mediatype":"movies",
        "title":"A Travelling Bird (青鳥遠行)", "year":1985, "date":"1985-03-12",
        "licenseurl":"http://creativecommons.org/licenses/publicdomain/"
    })
}

fn hits(r: &Release, row: Value) -> Vec<String> {
    r.items(&json!({"response":{"docs":[row]}})).into()
}

#[test]
fn searches_the_public_title_in_both_scripts_and_rechecks_the_edition() {
    for title in ["青鸟远行", "青鳥遠行"] {
        let mut t = metadata();
        t.series = title.to_owned();
        let release = Release::new(&t).unwrap();
        let address = release.query();
        assert_eq!(address.host_str(), Some("archive.org"));
        assert_eq!(address.path(), "/advancedsearch.php");
        let params = address.query_pairs().collect::<Vec<_>>();
        assert_eq!(params.len(), 4);
        assert_eq!(
            params[0].1,
            r#"mediatype:movies AND year:1985 AND (title:"青鸟远行" OR title:"青鳥遠行")"#
        );
        assert_eq!(hits(&release, item()), ["blue_bird"]);
        assert!(release.accepts(&item(), "blue_bird"));
        assert!(!release.accepts(&item(), "something_else"));
        let mut row = item();
        row["date"] = json!("1986");
        assert!(!release.accepts(&row, "blue_bird"));
        row["date"] = json!("1985-13-01");
        assert!(!release.accepts(&row, "blue_bird"));
        row["date"] = json!("1985");
        row["mediatype"] = json!("texts");
        assert!(!release.accepts(&row, "blue_bird"));
        t.original = "A Travelling Bird".into();
        let alternate = Release::new(&t).unwrap();
        row["title"] = json!("An Unrelated Sequel (青鳥遠行)");
        assert!(hits(&alternate, row.clone()).is_empty());
        row["title"] = json!("A Travelling Bird (1985)");
        assert_eq!(hits(&alternate, row), ["blue_bird"]);
    }
}

#[test]
fn rejects_unsafe_items_remakes_restrictions_and_ambiguous_licenses() {
    let release = Release::new(&metadata()).unwrap();
    for (key, value) in [
        ("year", json!(1986)),
        ("year", Value::Null),
        ("title", json!("青鸟远行 2")),
        ("title", json!("A Bird 2 (青鸟远行)")),
        ("title", json!("青鸟远行 (2020)")),
        ("title", json!("青鸟远行 S01E01")),
        ("title", json!("青鸟远行 (预告)")),
        ("identifier", json!("release/../name")),
        ("identifier", json!("other%2Fname")),
        ("identifier", json!("episode.S02E01")),
        ("identifier", json!("blue-bird-1999")),
        ("identifier", json!(".cache")),
        ("licenseurl", Value::Null),
        (
            "licenseurl",
            json!("https://creativecommons.org.evil/licenses/by/4.0/"),
        ),
        (
            "licenseurl",
            json!("https://creativecommons.org/licenses/by-nd/4.0/"),
        ),
        ("access-restricted-item", json!("true")),
        ("is_dark", json!(true)),
    ] {
        let mut row = item();
        row[key] = value;
        assert!(hits(&release, row.clone()).is_empty(), "{row}");
    }
    let mut docs = Vec::new();
    for (n, license) in [
        "publicdomain/zero/1.0",
        "licenses/by/4.0",
        "licenses/by-sa/3.0",
        "publicdomain/mark/1.0",
    ]
    .iter()
    .enumerate()
    {
        let mut row = item();
        row["licenseurl"] = json!(format!("https://creativecommons.org/{license}/"));
        row["identifier"] = json!(format!("item-{n}"));
        assert_eq!(hits(&release, row.clone()).len(), 1);
        docs.extend([row.clone(), row]);
    }
    assert_eq!(
        release.items(&json!({"response":{"docs":docs}})).len(),
        MAX_ITEMS
    );
}

#[test]
fn requires_one_episode_in_both_the_title_and_subtitle_stem() {
    let mut t = metadata();
    t.kind = "tv".into();
    t.season = 2;
    assert!(Release::new(&t).is_none());
    t.episode = 5;
    let release = Release::new(&t).unwrap();
    assert!(
        release
            .query()
            .query_pairs()
            .next()
            .unwrap()
            .1
            .ends_with(r#" AND title:"S02E05""#)
    );
    let mut row = item();
    row["identifier"] = json!("blue_bird.S02E05");
    row["title"] = json!("青鳥遠行 S02E05");
    assert_eq!(hits(&release, row.clone()), ["blue_bird.S02E05"]);
    assert!(release.accepts(&row, "blue_bird.S02E05"));
    for (name, id) in [
        ("青鸟远行", "blue_bird.S02E05"),
        ("青鸟远行 S01E05", "blue_bird.S02E05"),
        ("青鸟远行 S02E05-E06", "blue_bird.S02E05"),
        ("青鸟远行 S02E05", "blue_bird"),
        ("青鸟远行 S02E05", "blue_bird.S02E04"),
        ("青鸟远行 S02E05", "blue_bird.S01E04.S02E05"),
    ] {
        row["title"] = json!(name);
        row["identifier"] = json!(id);
        assert!(hits(&release, row.clone()).is_empty(), "{row}");
    }
}

#[tokio::test]
async fn skips_private_review_and_unsafe_or_incomplete_metadata_before_networking() {
    for (key, value) in [
        ("private", json!(true)),
        ("review", json!(true)),
        ("year", json!(0)),
        ("episode", json!(1)),
        ("season", json!(-1)),
        ("language", json!("n/a")),
        ("series", json!("")),
        ("series", json!("film.mkv")),
        ("series", json!("folder/name")),
        ("series", json!("http://example.invalid")),
        ("series", json!("title\nprivate")),
        ("kind", json!("music")),
    ] {
        let mut v = json!({"kind":"movie", "series":"Blue Bird", "year":1985, "language":"en",
            "review":false,"auto_fill":false,"root":"/media","path":"/media/something",
            "version":"v","lease":"","file_id":"","duration":120});
        v[key] = value;
        let mut row = metadata();
        row.series = v["series"].as_str().unwrap().to_owned();
        row.year = v["year"].as_i64().unwrap() as i32;
        row.season = v["season"].as_i64().unwrap_or(0) as i32;
        row.episode = v["episode"].as_i64().unwrap_or(0) as i32;
        row.kind = v["kind"].as_str().unwrap().to_owned();
        let t: Task = serde_json::from_value(v).unwrap();
        assert!(
            Search::lookup(&t, row, true).await.unwrap().is_none(),
            "{key}"
        );
    }
    let mut t = metadata();
    assert!(public(&task()));
    t.original = "my@email.invalid".into();
    assert!(!Release::new(&t).unwrap().query().as_str().contains("email"));
}

#[tokio::test]
#[ignore = "requires an explicit public movie title, year and isolated media root"]
async fn public_subrip_smoke() {
    let title = env::var("MYMEDIA_TEST_ARCHIVE_TITLE").unwrap();
    let year = env::var("MYMEDIA_TEST_ARCHIVE_YEAR")
        .unwrap()
        .parse()
        .unwrap();
    let directory = tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let path = root.join("placeholder.mp4");
    fs::write(&path, b"fixture").unwrap();
    let mut t = task();
    t.path = path.to_string_lossy().into_owned();
    t.root = root.to_string_lossy().into_owned();
    t.version = format!("{}:0", version(&path.metadata().unwrap()));
    let mut row = metadata();
    row.series = title;
    row.year = year;
    t.language = env::var("MYMEDIA_TEST_ARCHIVE_LANGUAGE").unwrap_or_else(|_| "zh-CN".into());
    assert!(t.valid());
    let mut lookup = Search::lookup(&t, row, false).await.unwrap().unwrap();
    let (choice, cues) = lookup.next(&t).await.unwrap().unwrap();
    assert!(choice.matched && subtitle_text::matches(&cues, &t.language, true));
    assert!(cues.len() > 6);
    assert!(t.archive_guard().is_none());
    lookup.select(&t);
    assert_eq!(t.archive_guard(), Some("verified item"));
    eprintln!("{} · {} · {} cues", choice.source, choice.label, cues.len());
}

#[tokio::test]
async fn prefetch_replays_only_verified_files_and_marks_the_selected_edition() {
    let title = "青鸟远行";
    let query = json!({"response":{"docs":[item()]}}).to_string();
    let text = "1\n00:00:00,000 --> 00:00:01,000\n蓝鸟远行\n";
    let md5 = u128::from_be_bytes(Md5::digest(text.as_bytes()).into());
    let info = json!({"metadata":item(),"files":[{
        "source":"original","name":"blue_bird.zh.srt","size":text.len().to_string(),
        "md5":format!("{md5:032x}")
    }]})
    .to_string();
    let sites = fixtures(vec![
        site([
            response(200, &query),
            response(200, &info),
            response(200, text),
        ]),
        site([]),
        site([response(200, &query)]),
        site([response(200, &query), response(200, &info)]),
        site([response(200, &query), response(200, "{}")]),
        site([response(200, &query), response(200, "{}")]),
        site([
            response(200, &query),
            response(200, &info),
            response(200, "invalid"),
        ]),
        site([
            response(200, &query),
            response(200, &info),
            response(200, text),
        ]),
        site([
            response(200, &query),
            response(200, &{
                let mut two: Value = serde_json::from_str(&info).unwrap();
                let mut other = two["files"][0].clone();
                other["name"] = json!("blue_bird.en.srt");
                two["files"].as_array_mut().unwrap().push(other);
                two.to_string()
            }),
            response(200, text),
        ]),
    ]);
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("movie.mp4");
    fs::write(&path, b"video").unwrap();
    let mut t = task();
    t.version = "5:0".into();
    t.path = path.to_str().unwrap().into();
    let request = || Prefetch {
        kind: "movie",
        provider: "wikidata",
        id: "Q123",
        season: 0,
        language: "zh-CN",
        root: "library",
    };
    let fields = json!({"title":title,"date":"1985-04-02"});
    assert_eq!(
        prepare::<Task>(request(), None, 1).await.unwrap(),
        "等待作品资料"
    );
    assert_eq!(
        CONFIG
            .scope("0", prepare::<Task>(request(), Some(&fields), 0))
            .await
            .unwrap(),
        "未开启在线字幕"
    );
    assert_eq!(
        prepare::<Task>(request(), Some(&json!({})), 0)
            .await
            .unwrap(),
        "等待确认年份或集号"
    );
    let cached = || Metadata {
        guard: "cached".into(),
        ..metadata()
    };
    MOCKS
        .scope(sites, async {
            CACHE
                .scope(Default::default(), async {
                    assert_eq!(
                        prepare::<Task>(request(), Some(&fields), 1).await.unwrap(),
                        "已缓存，待校时"
                    );
                    let mut search = Search::lookup(&t, cached(), true).await.unwrap().unwrap();
                    let (choice, cues) = search.next(&t).await.unwrap().unwrap();
                    assert!(choice.matched);
                    assert_eq!(cues[0].text, "蓝鸟远行");
                    assert!(search.next(&t).await.is_none());
                    assert!(t.archive_guard().is_none());
                    search.select(&t);
                    assert_eq!(t.archive_guard(), Some("cached"));
                })
                .await;
            for _ in 0..2 {
                let mut search = Search::lookup(&t, cached(), true).await.unwrap().unwrap();
                assert!(matches!(search.next(&t).await, Some(Err(UNAVAILABLE))));
                assert!(search.next(&t).await.is_none());
            }
            let mut search = Search::lookup(&t, cached(), true).await.unwrap().unwrap();
            assert!(search.next(&t).await.is_none());
            for _ in 0..2 {
                assert_eq!(
                    prepare::<Task>(request(), Some(&fields), 0).await.unwrap(),
                    "暂无匹配，入库后查指纹"
                );
            }
            assert_eq!(
                prepare::<Task>(request(), Some(&fields), 0).await,
                Err("字幕缓存写入失败")
            );
            let mut search = Search::lookup(&t, cached(), true).await.unwrap().unwrap();
            assert!(search.next(&t).await.unwrap().unwrap().0.matched);
        })
        .await;
}

#[test]
fn checks_identity_fields_aliases_and_optional_years() {
    for (provider, id, valid) in [
        ("imdb", "tt123", true),
        ("local", "42", false),
        ("wikidata", "Qx", false),
        ("wikidata", "Q0", false),
    ] {
        let mut meta = metadata();
        meta.provider = provider.into();
        meta.external_id = id.into();
        assert_eq!(Release::new(&meta).is_some(), valid);
    }
    for name in ["x".repeat(241), "film.srt".into()] {
        let mut meta = metadata();
        meta.series = name;
        assert!(Release::new(&meta).is_none());
    }
    let release = Release::new(&metadata()).unwrap();
    let mut row = item();
    row["identifier"] = Value::Null;
    assert!(hits(&release, row.clone()).is_empty());
    for id in ["blue-1985", "blue-1234"] {
        row["identifier"] = json!(id);
        assert_eq!(hits(&release, row.clone()), [id]);
    }
    let mut row = item();
    row["private"] = json!(false);
    row["date"] = json!("1985");
    for year in [Value::Null, json!("1985"), json!(1985), json!(1984)] {
        row["year"] = year;
        assert_eq!(release.accepts(&row, "blue_bird"), row["year"] != 1984);
    }
    row["year"] = json!(1985);
    row["licenseurl"] = Value::Null;
    assert!(!release.accepts(&row, "blue_bird"));
    let mut row = item();
    for (name, valid) in [
        ("青鸟远行 (A)", false),
        ("青鸟远行 (English)", true),
        ("青鸟远行 (青鳥遠行)", true),
        ("X( (Y)", false),
        ("X (Y))", false),
        (&"x".repeat(513), false),
    ] {
        row["title"] = json!(name);
        assert_eq!(release.accepts(&row, "blue_bird"), valid, "{name}");
    }
}

#[tokio::test]
async fn rechecks_consent_before_cached_or_remote_access() {
    let mut t = task();
    t.auto_fill = true;
    let request = Prefetch {
        kind: "series",
        provider: "imdb",
        id: "tt123",
        season: 1,
        language: "en",
        root: "library",
    };
    assert_eq!(
        prepare::<Task>(request, Some(&json!({"title":"Film","date":"1985"})), 0)
            .await
            .unwrap(),
        "等待确认年份或集号"
    );
    let dir = tempdir().unwrap();
    let video = dir.path().join("episode.mp4");
    fs::write(&video, b"film").unwrap();
    let url = Release::new(&metadata()).unwrap().query();
    MOCKS
        .scope(fixtures(vec![site([response(200, "ok")])]), async {
            let mut access = Access::new(Default::default()).unwrap();
            t.private = true;
            assert_eq!(access.get(&t, url.clone(), 10).await, Err(UNAVAILABLE));
            t.private = false;
            assert_eq!(access.get(&t, url.clone(), 10).await, Err(UNAVAILABLE));
            t.path = video.to_str().unwrap().into();
            t.root = dir.path().to_str().unwrap().into();
            t.version = "4:0".into();
            assert_eq!(access.get(&t, url.clone(), 10).await, Err(UNAVAILABLE));
            fs::write(dir.path().join(".media-subscriptions-root"), []).unwrap();
            assert_eq!(access.get(&t, url, 10).await.unwrap(), b"ok");
        })
        .await;
}
