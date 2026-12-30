use super::{
    Candidate, Fingerprints, Host, Provider, Scope, dialogue, distributed, enabled, find,
    providers, search_plan,
};
use crate::{
    Cue, Work,
    discovery::{archive::Metadata, job::Task},
    providers::tests::{MOCKS, fixtures, response, site},
    shooter::API,
};
use md5::{Digest, Md5};
use serde_json::json;
use std::{env, fs, mem, process::Command, thread};
use tempfile::NamedTempFile;

#[derive(Default)]
struct Session {
    identity: Option<Metadata>,
    identity_requests: Vec<bool>,
    local: bool,
    offline: bool,
    lookups: Vec<(Fingerprints, bool)>,
    replies: Vec<Candidate>,
    verified: Vec<bool>,
    skipped: Vec<&'static str>,
}

impl Host for Session {
    type Track = String;
    fn remote(&self) -> bool {
        !self.local
    }
    async fn archive_metadata(&mut self, wait: bool) -> Work<Option<Metadata>> {
        self.identity_requests.push(wait);
        Ok(self.identity.take())
    }
    async fn lookup(&mut self, input: Fingerprints, foreign: bool) -> Work<Vec<Candidate>> {
        self.lookups.push((input, foreign));
        if self.offline {
            return Err(providers::UNAVAILABLE);
        }
        Ok(mem::take(&mut self.replies))
    }
    async fn stage(&mut self, stage: &'static str) -> Work<()> {
        assert!(!stage.is_empty());
        Ok(())
    }
    async fn verify(&mut self, candidate: Candidate, by_title: bool) -> Work<Option<String>> {
        self.verified.push(by_title);
        Ok((!candidate.cues.is_empty()).then_some(candidate.label))
    }
    fn skip(&mut self, reason: &'static str) {
        self.skipped.push(reason);
    }
}

fn job(size: usize) -> (NamedTempFile, Task) {
    let video = NamedTempFile::new().unwrap();
    fs::write(video.path(), vec![0; size]).unwrap();
    let task = serde_json::from_value(json!({
        "kind":"movie","review":false,"private":false,"auto_fill":false,
        "language":"en","duration":120.0,"version":format!("{size}:0"),
        "path":video.path(),"root":video.path().parent().unwrap()
    }))
    .unwrap();
    (video, task)
}

fn candidate(label: &str) -> Candidate {
    Candidate {
        label: label.into(),
        matched: label == "en",
        cues: vec![Cue {
            start: 0,
            end: 1000,
            text: "Hello".into(),
        }],
        source: "test".into(),
    }
}

#[tokio::test]
async fn batches_two_fingerprints_once_and_refuses_private_review_or_changed_input() {
    let (_video, mut task) = job(131072);
    let mut host = Session::default();
    task.private = true;
    assert!(
        find(&task, true, Scope::TargetOnly, &mut host)
            .await
            .unwrap()
            .is_none()
    );
    task.private = false;
    task.review = true;
    assert!(
        find(&task, true, Scope::TargetOnly, &mut host)
            .await
            .unwrap()
            .is_none()
    );
    task.review = false;
    task.version = "changed".into();
    assert!(
        find(&task, true, Scope::TargetOnly, &mut host)
            .await
            .unwrap()
            .is_none()
    );
    assert!(host.lookups.is_empty());
    task.version = "131072:0".into();
    let mut rejected = candidate("en");
    rejected.cues.clear();
    host.replies = vec![candidate("fr"), rejected, candidate("en")];
    let found = find(&task, true, Scope::TargetOnly, &mut host)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found, ("en".into(), "test".into()));
    assert_eq!(host.verified, [false, false]);
    assert_eq!(host.lookups.len(), 1);
    let (request, foreign) = &host.lookups[0];
    assert_eq!(request.size, 131072);
    assert_eq!(request.open_hash, "0000000000020000");
    assert_eq!(request.shooter_hash.len(), 131);
    assert!(!foreign);
    assert!(host.identity_requests.is_empty());
}

#[tokio::test]
async fn handles_empty_sites_small_media_and_foreign_fallback() {
    let (_video, task) = job(131072);
    let mut host = Session::default();
    host.replies.push(candidate("ja"));
    let found = find(&task, false, Scope::IncludeForeign, &mut host)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.0, "ja");
    assert!(found.1.contains("翻译"));
    assert!(host.lookups[0].0.shooter_hash.is_empty());
    assert!(host.lookups[0].1);
    let (_video, task) = job(8192);
    assert!(search_plan(&task, true, false, true).is_empty());
    assert!(!search_plan(&task, true, true, true).is_empty());
    assert!(
        find(&task, true, Scope::HaveFallback, &mut host)
            .await
            .unwrap()
            .is_none()
    );
    assert!(host.lookups[1].0.open_hash.is_empty());
    assert!(!host.lookups[1].0.shooter_hash.is_empty());
    let (_video, task) = job(3200);
    assert!(
        find(&task, true, Scope::TargetOnly, &mut host)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(host.lookups.len(), 2);
}

#[test]
fn enables_sources_only_for_valid_intake_and_requires_dialogue_across_all_thirds() {
    for (subscribed, intake) in [(true, true), (true, false), (false, true), (false, false)] {
        assert_eq!(enabled(None, subscribed, intake), subscribed && intake);
        assert!(enabled(Some("1"), subscribed, intake));
        assert!(!enabled(Some("0"), subscribed, intake));
    }
    let (_video, task) = job(8192);
    assert_eq!(
        providers(&task, true, false),
        [Provider::Shooter, Provider::Archive]
    );
    assert_eq!(providers(&task, false, true), [Provider::OpenSubtitles]);
    let mut cues = vec![];
    for start in [0, 100, 1000, 40000, 41000, 80000, 81000] {
        cues.push(Cue {
            start,
            end: start + 500,
            text: "Hello".into(),
        });
    }
    assert!(dialogue(&cues, "en"));
    assert!(distributed(&cues, 120.));
    assert!(!distributed(&cues, 60.));
    assert!(!distributed(&cues, f64::NAN));
    cues[0].text = "♪".into();
    cues[1].text = "...".into();
    assert!(!distributed(&cues, 120.));
    for (start, end) in [(-1, 10), (2, 2), (0, 120001)] {
        cues[0].start = start;
        cues[0].end = end;
        assert!(!distributed(&cues, 120.));
    }
}

#[tokio::test]
async fn local_hash_sources_advance_on_errors_and_do_not_requery_a_paid_ticket() {
    const KEY: &str = "MYMEDIA_OPENSUBTITLES_API_KEY";
    if env::var(KEY).as_deref() != Ok("offline-fixture") {
        let child = Command::new(env::current_exe().unwrap())
            .args(["--exact", thread::current().name().unwrap()])
            .env(KEY, "offline-fixture")
            .output()
            .unwrap();
        assert!(
            child.status.success() && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
            "{child:?}"
        );
        return;
    }
    let (_video, task) = job(131072);
    let hit = json!({"data":[{"attributes":{"moviehash_match":true,"language":"en","files":[{"file_id":12}]}}]});
    let link = format!("{API}?fetch={:040}%3D%3D&nonce=%00%FF0123456789abcd", 1);
    let reply = json!([{"Files":[{"Ext":"srt","Link":link}],"Delay":0}]);
    let text="1\n00:00:01,000 --> 00:00:02,000\nOur train will arrive at the station just before sunset.\n\n".repeat(8);
    let sites = fixtures(vec![
        site([
            response(200, &hit.to_string()),
            response(200, r#"{"link":"https://dl.opensubtitles.org/track.srt"}"#),
            response(200, &text),
        ]),
        site([response(200, &hit.to_string()), response(429, "")]),
        site([response(200, &reply.to_string()), response(200, &text)]),
    ]);
    let mut host = Session {
        local: true,
        ..Default::default()
    };
    MOCKS
        .scope(sites, async {
            let first = find(&task, true, Scope::TargetOnly, &mut host)
                .await
                .unwrap()
                .unwrap();
            assert!(first.1.contains("OpenSubtitles"));
            let second = find(&task, true, Scope::TargetOnly, &mut host)
                .await
                .unwrap()
                .unwrap();
            assert!(second.1.contains("射手"));
            assert_eq!(host.skipped, [providers::UNAVAILABLE]);
            assert!(host.lookups.is_empty());
            let (_video, short) = job(1024);
            assert!(
                find(&short, false, Scope::TargetOnly, &mut host)
                    .await
                    .unwrap()
                    .is_none()
            );
        })
        .await;
}

#[tokio::test]
async fn archive_fallback_requires_distributed_cues_and_selects_only_the_accepted_edition() {
    let (_video, task) = job(131072);
    let identity = serde_json::from_value(json!({
        "kind":"movie","provider":"wikidata","external_id":"Q123","series":"Blue Bird",
        "original":"","season":0,"episode":0,"year":1985,"guard":"verified"
    }))
    .unwrap();
    let meta = json!({"identifier":"blue_bird","mediatype":"movies","title":"Blue Bird","year":1985,"date":"1985-03-12","licenseurl":"http://creativecommons.org/licenses/publicdomain/"});
    let query = json!({"response":{"docs":[meta]}}).to_string();
    let short = "1\n00:00:01,000 --> 00:00:02,000\nHello\n";
    let cues = [0, 1, 40, 41, 80, 81]
        .map(|t| {
            format!(
                "1\n00:{:02}:{:02},000 --> 00:{:02}:{:02},500\nHello\n\n",
                t / 60,
                t % 60,
                t / 60,
                t % 60
            )
        })
        .join("");
    let row = |name: &str, text: &str| json!({"name":name,"source":"original","size":text.len().to_string(),"md5":format!("{:032x}",u128::from_be_bytes(Md5::digest(text.as_bytes()).into()))});
    let info=json!({"metadata":meta,"files":[row("blue_bird.en.srt",short),row("blue_bird-en.srt",&cues)]}).to_string();
    let sources = fixtures(vec![site([
        response(200, &query),
        response(200, &info),
        response(200, short),
        response(200, &cues),
    ])]);
    let mut host = Session {
        offline: true,
        identity: Some(identity),
        ..Default::default()
    };
    let result = MOCKS
        .scope(sources, find(&task, true, Scope::TargetOnly, &mut host))
        .await
        .unwrap()
        .unwrap();
    assert!(result.1.contains("档案字幕"));
    assert_eq!(host.skipped, [providers::UNAVAILABLE, providers::REJECTED]);
    assert_eq!(host.verified, [true]);
    assert_eq!(task.archive_guard(), Some("verified"));
    assert_eq!(host.identity_requests, [false]);
}

#[tokio::test]
async fn only_asks_the_host_to_wait_for_automatic_jobs_without_a_fallback() {
    let (_video, mut task) = job(1024);
    task.auto_fill = true;
    let mut host = Session::default();
    for scope in [
        Scope::TargetOnly,
        Scope::IncludeForeign,
        Scope::HaveFallback,
    ] {
        assert!(find(&task, true, scope, &mut host).await.unwrap().is_none());
    }
    assert_eq!(host.identity_requests, [true, true, false]);
    task.language.clear();
    assert!(
        find(&task, true, Scope::TargetOnly, &mut host)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(host.identity_requests.len(), 3);
    assert!(host.lookups.is_empty());
}
