use super::{Fingerprints, Sources, UNAVAILABLE, bounded, mirrors, subtitlecat_query};
use crate::{
    Cue, Work,
    archive::url,
    opensubtitles::Candidate,
    shooter::{API, BAD},
};
use http::Response;
use reqwest::{Request, RequestBuilder};
use serde_json::json;
use std::{collections::VecDeque, sync::Mutex, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const SRT: &str = "1\n00:00:01,000 --> 00:00:02,000\nHello world\n";
const BUDGET: Duration = Duration::from_secs(5);

pub(crate) struct Fixture {
    replies: Mutex<VecDeque<reqwest::Response>>,
    requests: Mutex<Vec<Request>>,
}

tokio::task_local! {
    pub(crate) static MOCKS: Mutex<VecDeque<Fixture>>;
}

pub(super) fn fixture() -> Option<Fixture> {
    MOCKS
        .try_with(|q| {
            q.lock()
                .unwrap()
                .pop_front()
                .expect("unexpected provider access")
        })
        .ok()
}

impl Fixture {
    pub(super) fn respond(&self, builder: RequestBuilder) -> Work<reqwest::Response> {
        self.requests.lock().unwrap().push(builder.build().unwrap());
        let mut replies = self.replies.lock().unwrap();
        replies.pop_front().ok_or(UNAVAILABLE)
    }
}

fn access(enabled: bool) -> impl Fn() -> bool {
    move || enabled
}

pub(crate) fn site(replies: impl IntoIterator<Item = reqwest::Response>) -> Sources {
    let mut client = Sources::new().unwrap();
    client.fixture = Some(Fixture {
        replies: Mutex::new(replies.into_iter().collect()),
        requests: Mutex::new(vec![]),
    });
    client
}

pub(crate) fn response(status: u16, text: &str) -> reqwest::Response {
    Response::builder()
        .status(status)
        .body(text.to_owned())
        .unwrap()
        .into()
}

fn listing() -> reqwest::Response {
    let reply = json!({"data":[{"attributes":{"moviehash_match": true,"language":"en","files":[{"file_id":34}]}}]});
    response(200, &reply.to_string())
}

fn ticket() -> reqwest::Response {
    response(200, r#"{"link":"https://dl.opensubtitles.org/track.srt"}"#)
}

#[tokio::test]
async fn downloads_exact_hash_once_and_keeps_key_off_the_file_host() {
    let client = site([listing(), ticket(), response(200, SRT)]);
    let mut search = client
        .opensubtitles(
            "key".into(),
            "0123456789abcdef".into(),
            1000000,
            "en",
            false,
        )
        .await
        .unwrap();
    let (choice, cues) = search.next().await.unwrap().unwrap();
    assert_eq!(choice.id, 34);
    assert_eq!(cues[0].text, "Hello world");
    assert!(search.next().await.is_none());
    let requests = search
        .sources
        .fixture
        .as_ref()
        .unwrap()
        .requests
        .lock()
        .unwrap();
    assert_eq!(requests.len(), 3);
    assert_eq!(
        requests[0].url().query().unwrap(),
        "moviebytesize=1000000&moviehash=0123456789abcdef"
    );
    assert_eq!(requests[0].headers()["Api-Key"], "key");
    assert_eq!(requests[1].headers()["Api-Key"], "key");
    assert_eq!(requests[1].method(), "POST");
    assert_eq!(
        requests[1].body().unwrap().as_bytes().unwrap(),
        br#"{"file_id":34,"sub_format":"srt"}"#
    );
    assert!(!requests[2].headers().contains_key("Api-Key"));
}

async fn first(replies: Vec<reqwest::Response>) -> Work<(Candidate, Vec<Cue>)> {
    let mut result = site(replies)
        .opensubtitles("k".into(), "0123456789abcdef".into(), 123, "en", false)
        .await?;
    result.next().await.unwrap()
}

#[tokio::test]
async fn never_follows_foreign_tickets_or_retries_a_refused_download() {
    for status in [401, 429, 500] {
        assert!(matches!(
            first(vec![response(status, "")]).await,
            Err(UNAVAILABLE)
        ));
    }
    assert!(
        first(vec![
            listing(),
            response(200, r#"{"link":"https://dl.opensubtitles.org.invalid/x"}"#)
        ])
        .await
        .is_err()
    );
    assert!(
        first(vec![listing(), response(200, r#"{}"#)])
            .await
            .is_err()
    );
    assert!(matches!(
        first(vec![listing(), ticket(), response(429, "")]).await,
        Err(UNAVAILABLE)
    ));
    assert!(first(vec![listing(), ticket()]).await.is_err());
    assert!(
        first(vec![listing(), response(200, "bad json")])
            .await
            .is_err()
    );
    assert!(
        first(vec![listing(), response(200, r#"{"link":"bad-url"}"#)])
            .await
            .is_err()
    );
    assert!(first(vec![listing()]).await.is_err());
    assert!(first(vec![response(200, "bad json")]).await.is_err());
}

#[tokio::test]
async fn enforces_body_limits_with_or_without_content_length() {
    let fixed: reqwest::Response = Response::builder()
        .header("content-length", "5")
        .body("12345")
        .unwrap()
        .into();
    assert!(bounded(fixed, 4, BAD).await.is_err());
    assert!(bounded(response(200, "12345"), 4, BAD).await.is_err());
    assert_eq!(
        bounded(response(200, "1234"), 4, BAD).await.unwrap(),
        b"1234"
    );
}

#[tokio::test]
async fn archive_follows_one_matching_storage_redirect_and_rechecks_access() {
    let original = url("/download/bird/bird.en.srt");
    let redirect = || {
        Response::builder()
            .status(302)
            .header(
                "location",
                "https://ia800123.us.archive.org/1/items/bird/bird.en.srt",
            )
            .body("")
            .unwrap()
            .into()
    };
    let source = site([
        redirect(),
        response(200, SRT),
        redirect(),
        redirect(),
        response(404, ""),
        response(500, ""),
    ]);
    assert_eq!(
        source
            .archive(original.clone(), 1024, access(true))
            .await
            .unwrap(),
        SRT.as_bytes()
    );
    for expected in [UNAVAILABLE, crate::archive::BAD, UNAVAILABLE] {
        assert_eq!(
            source.archive(original.clone(), 1024, access(true)).await,
            Err(expected)
        );
    }
    assert!(source.archive(original, 1024, access(false)).await.is_err());
}

#[tokio::test]
async fn shooter_uses_only_dummy_filename_and_keeps_binary_tickets() {
    let link = format!("{API}?fetch={:040}%3D%3D&nonce=%00%FF0123456789abcd", 1);
    let reply = json!([{"Files":[{"Ext":"srt","Link":link}],"Delay":42}]);
    let source = site([
        response(200, &reply.to_string()),
        response(200, SRT),
        response(408, ""),
        response(500, ""),
        response(302, ""),
    ]);
    let tickets = source
        .shooter_lookup("abc;def", "zh", access(true))
        .await
        .unwrap()
        .unwrap();
    let ticket = &tickets[0];
    assert_eq!(
        source
            .shooter_download(ticket, access(true))
            .await
            .unwrap()
            .unwrap(),
        SRT.as_bytes()
    );
    assert!(
        source
            .shooter_lookup("abc;def", "en", access(true))
            .await
            .is_err()
    );
    assert!(
        source
            .shooter_lookup("abc;def", "en", access(true))
            .await
            .is_err()
    );
    assert!(
        source
            .shooter_lookup("abc;def", "en", access(true))
            .await
            .is_err()
    );
    assert!(
        source
            .shooter_lookup("abc;def", "en", access(false))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        source
            .shooter_download(ticket, access(false))
            .await
            .unwrap()
            .is_none()
    );
    let reqs = source.fixture.as_ref().unwrap().requests.lock().unwrap();
    for (index, label) in [(0, "chn"), (2, "eng")] {
        assert_eq!(reqs[index].method(), "POST");
        assert_eq!(reqs[index].url().as_str(), API);
        assert_eq!(
            reqs[index].body().unwrap().as_bytes().unwrap(),
            format!("filehash=abc%3Bdef&pathinfo=video.mkv&format=json&lang={label}").as_bytes()
        );
    }
    assert_eq!(reqs[1].url().as_str(), link);
}

#[tokio::test]
async fn subtitlecat_only_requests_the_exact_identifier_and_validates_the_track() {
    assert!(subtitlecat_query("TST-001", "und").is_none());
    for (lang, label) in [("en", "en"), ("zh-CN", "zh-CN"), ("zh-HK", "zh-TW")] {
        let (url, target) = subtitlecat_query("TST-001", lang).unwrap();
        assert_eq!(label, target);
        assert_eq!(
            url.as_str(),
            "https://www.subtitlecat.com/index.php?search=TST-001"
        );
    }
    let (url, _) = subtitlecat_query("TST-001", "ja").unwrap();
    let source = site([
        response(403, ""),
        response(
            200,
            &SRT.replace("Hello world", "明天我们一起去公园吧\n")
                .repeat(10),
        ),
    ]);
    assert_eq!(
        source.subtitlecat(url.clone(), BUDGET).await,
        Err(UNAVAILABLE)
    );
    assert!(source.subtitlecat_track(None, "zh-CN").await.is_none());
    assert_eq!(
        source
            .subtitlecat_track(Some(url), "zh-CN")
            .await
            .unwrap()
            .len(),
        10
    );
}

#[tokio::test]
async fn mirrors_share_the_budget_only_among_valid_distinct_endpoints() {
    let mut list = mirrors(
        Some("https://example.org"),
        Some(
            "invalid ftp://example.org https://u@example.org https://:pw@example.org https://example.org#x https://example.org/ https://example.net https://example.com http://unused.org",
        ),
        BUDGET,
    );
    assert_eq!(list.len(), 3);
    let mirror = &mut list[0];
    mirror.sources = site([
        response(404, ""),
        response(500, ""),
        response(408, ""),
        response(400, ""),
        response(401, ""),
    ]);
    assert!(mirror.read("file").await.unwrap().is_none());
    for _ in 0..4 {
        assert!(mirror.read("file").await.is_err());
    }
    assert!(!mirror.available());
    assert!(mirror.read("file").await.unwrap().is_none());
    list[1].sources = site([]);
    assert!(list[1].read("file").await.is_err());
    assert!(!list[1].available());
}

#[tokio::test]
async fn mirror_sends_one_escaped_basename_without_the_library_path() {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/mirror", socket.local_addr().unwrap());
    let mut list = mirrors(Some(&base), None, BUDGET);
    let serve = async {
        let (mut peer, _) = socket.accept().await.unwrap();
        let mut buf = [0; 4096];
        let n = peer.read(&mut buf).await.unwrap();
        assert!(buf[..n].starts_with(b"GET /mirror/A%20Movie.en.srt HTTP/1.1"));
        let text = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
            SRT.len(),
            SRT
        );
        peer.write_all(text.as_bytes()).await.unwrap();
    };
    let (cues, ()) = tokio::join!(list[0].read("A Movie.en.srt"), serve);
    assert_eq!(cues.unwrap().unwrap()[0].text, "Hello world");
}

#[tokio::test]
async fn advances_to_another_hash_match_but_stops_on_a_refused_ticket() {
    let item = |id| {
        json!({"attributes":{
            "language":"en", "moviehash_match":true, "files":[{"file_id":id}]
        }})
    };
    let reply = json!({"data":[item(1),item(1),item(2),item(3),item(4)]});
    let mut downloads = site([
        response(200, &reply.to_string()),
        ticket(),
        response(200, "invalid"),
        ticket(),
        response(200, SRT),
        ticket(),
        response(200, "invalid"),
    ])
    .opensubtitles("key".into(), "hash".into(), 123, "en-GB", true)
    .await
    .unwrap();
    assert!(matches!(downloads.next().await, Some(Err(_))));
    let (choice, cues) = downloads.next().await.unwrap().unwrap();
    assert_eq!(choice.id, 2);
    assert_eq!(cues[0].text, "Hello world");
    assert!(matches!(downloads.next().await, Some(Err(_))));
    assert!(downloads.next().await.is_none());
    {
        let requests = downloads
            .sources
            .fixture
            .as_ref()
            .unwrap()
            .requests
            .lock()
            .unwrap();
        assert_eq!(requests.len(), 7);
        let ids: Vec<_> = requests
            .iter()
            .filter(|r| r.method() == "POST")
            .map(|r| {
                serde_json::from_slice::<serde_json::Value>(r.body().unwrap().as_bytes().unwrap())
                    .unwrap()["file_id"]
                    .as_u64()
                    .unwrap()
            })
            .collect();
        assert_eq!(ids, [1, 2, 3]);
    }
    let mut limited = site([response(200, &reply.to_string()), response(429, "")])
        .opensubtitles("key".into(), "hash".into(), 123, "en-GB", true)
        .await
        .unwrap();
    assert!(matches!(limited.next().await, Some(Err(UNAVAILABLE))));
    assert!(limited.next().await.is_none());
    assert_eq!(
        limited
            .sources
            .fixture
            .as_ref()
            .unwrap()
            .requests
            .lock()
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn provider_never_follows_redirects_and_limits_chunked_payloads() {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", socket.local_addr().unwrap());
    let replies = [
        "HTTP/1.1 302 Found\r\nConnection: close\r\nLocation: /outside\r\nContent-Length: 0\r\n\r\n",
        "HTTP/1.1 200 OK\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n[]\r\n4\r\nmore\r\n0\r\n\r\n",
    ];
    let serve = async {
        for reply in replies {
            let (mut peer, _) = socket.accept().await.unwrap();
            let mut buf = [0; 4096];
            let n = peer.read(&mut buf).await.unwrap();
            assert!(buf[..n].starts_with(b"GET / HTTP/1.1"));
            peer.write_all(reply.as_bytes()).await.unwrap();
        }
    };
    let fetch = async {
        let site = Sources::new().unwrap();
        let redirect = site.send(site.http.get(&base)).await.unwrap();
        assert!(redirect.status().is_redirection());
        let chunks = site.send(site.http.get(&base)).await.unwrap();
        assert!(chunks.content_length().is_none());
        assert_eq!(bounded(chunks, 4, BAD).await, Err(BAD));
    };
    tokio::time::timeout(BUDGET, async { tokio::join!(serve, fetch) })
        .await
        .unwrap();
}

fn query() -> Fingerprints<'static> {
    Fingerprints {
        open: "0123456789abcdef",
        shooter: "",
        size: 131072,
        language: "en-GB",
        allow_foreign: false,
        duration: 10.,
    }
}

#[tokio::test]
async fn rejects_non_fingerprints_before_accessing_any_site() {
    let q = query();
    let wrong = "f".repeat(131);
    let invalid = [
        Fingerprints { open: "", ..q },
        Fingerprints {
            open: "file.mkv",
            ..q
        },
        Fingerprints {
            open: "invalid-16-digit",
            ..q
        },
        Fingerprints { size: 500, ..q },
        Fingerprints {
            shooter: "https://example.org",
            ..q
        },
        Fingerprints {
            shooter: &wrong,
            ..q
        },
        Fingerprints {
            language: "invalid",
            ..q
        },
        Fingerprints {
            duration: f64::NAN,
            ..q
        },
    ];
    MOCKS
        .scope(Mutex::new(VecDeque::new()), async {
            for query in invalid {
                assert!(query.lookup(Some("k".into())).await.is_err());
            }
            assert!(q.lookup(None).await.unwrap().is_empty());
            assert!(q.lookup(Some(" ".into())).await.unwrap().is_empty());
        })
        .await;
}

pub(crate) fn fixtures(sites: Vec<Sources>) -> Mutex<VecDeque<Fixture>> {
    Mutex::new(
        sites
            .into_iter()
            .map(|site| site.fixture.unwrap())
            .collect(),
    )
}

#[tokio::test]
async fn fingerprint_lookup_filters_rejections_and_stops_after_one_paid_track() {
    let data = [1,2,3].map(|id|json!({"attributes":{"moviehash_match":true,"language":"en","files":[{"file_id":id}]}}));
    let choices = json!({"data":data});
    let source = site([
        response(200, &choices.to_string()),
        ticket(),
        response(200, "broken"),
        ticket(),
        response(200, &SRT.replace("Hello world", "你好")),
        ticket(),
        response(200, SRT),
    ]);
    let q = query();
    let tracks = MOCKS
        .scope(fixtures(vec![source]), q.lookup(Some("k".into())))
        .await
        .unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].label, "en");
    assert!(tracks[0].matched);
    assert!(tracks[0].source.contains("OpenSubtitles"));
    assert_eq!(tracks[0].srt, format!("{SRT}\n"));
    let refused = site([listing(), response(429, "")]);
    assert_eq!(
        MOCKS
            .scope(fixtures(vec![refused]), q.lookup(Some("k".into())))
            .await
            .err(),
        Some(UNAVAILABLE)
    );
    let late = site([
        listing(),
        ticket(),
        response(200, &SRT.replace("02,000", "20,000")),
    ]);
    assert!(
        MOCKS
            .scope(fixtures(vec![late]), q.lookup(Some("k".into())))
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn queries_both_fingerprints_and_retains_the_other_source_after_a_refusal() {
    let hash = vec!["d".repeat(32); 4].join(";");
    let q = Fingerprints {
        shooter: &hash,
        language: "zh-CN",
        ..query()
    };
    let tickets = (1..=3)
        .map(|id| {
            let link = format!("{API}?fetch={id:040}%3D%3D&nonce=%00%FF0123456789abcd");
            json!({"Files":[{"Ext":"srt","Link":link}],"Delay":100})
        })
        .collect::<Vec<_>>();
    let srt = SRT.replace("Hello world", "今天天气很好");
    let shooter = site([
        response(200, &json!(tickets).to_string()),
        response(200, &srt),
        response(200, &srt),
        response(200, &srt),
    ]);
    let sources = fixtures(vec![site([response(500, "")]), shooter]);
    let tracks = MOCKS
        .scope(sources, q.lookup(Some("k".into())))
        .await
        .unwrap();
    assert_eq!(tracks.len(), 3);
    assert!(tracks[0].srt.contains("01,100"));
    assert!(tracks[0].source.contains("射手"));

    let native = site([
        response(200, &json!([tickets[0]]).to_string()),
        response(200, &srt),
        response(200, "[]"),
    ]);
    let foreign = site([listing(), ticket(), response(200, SRT)]);
    let both = Fingerprints {
        allow_foreign: true,
        ..q
    };
    let merged = MOCKS
        .scope(
            fixtures(vec![foreign, native]),
            both.lookup(Some("k".into())),
        )
        .await
        .unwrap();
    assert_eq!(merged.len(), 2);
    assert!(merged[0].matched && merged[0].source.contains("射手"));
    assert!(!merged[1].matched && merged[1].source.contains("OpenSubtitles"));
    let q = Fingerprints { open: "", ..q };
    let rejected = site([
        response(200, &json!(tickets).to_string()),
        response(200, "invalid"),
        response(408, ""),
    ]);
    assert_eq!(
        MOCKS
            .scope(fixtures(vec![rejected]), q.lookup(Some("k".into())))
            .await
            .err(),
        Some(UNAVAILABLE)
    );
}

#[tokio::test]
async fn public_search_skips_unconfigured_accounts_and_small_files() {
    let file = tempfile::NamedTempFile::new().unwrap();
    assert!(
        super::open::search(file.path(), "en", false)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        super::open::fingerprint(file.path().parent().unwrap())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn shooter_checks_liveness_before_both_network_steps() {
    let source = Sources::new().unwrap();
    assert!(
        source
            .shooter_lookup("", "zh", access(false))
            .await
            .unwrap()
            .is_none()
    );
    let ticket = crate::shooter::Ticket {
        url: API.parse().unwrap(),
        delay: 0,
        styled: false,
    };
    assert!(
        source
            .shooter_download(&ticket, access(false))
            .await
            .unwrap()
            .is_none()
    );
}
