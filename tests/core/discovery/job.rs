use super::{Job, Storage};
use crate::{Cue, Work};
use serde::Deserialize;
use std::{cell::RefCell, collections::HashMap, fs, path::Path, sync::OnceLock};
tokio::task_local! {
    pub(crate) static CACHE:RefCell<HashMap<String, Vec<u8>>>;
    pub(crate) static CONFIG:&'static str;
}

#[derive(Deserialize)]
pub(crate) struct Task {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    pub private: bool,
    pub review: bool,
    pub auto_fill: bool,
    pub language: String,
    pub path: String,
    pub root: String,
    pub version: String,
    pub duration: f64,
    #[serde(skip)]
    guard: OnceLock<String>,
}

pub fn version(meta: &fs::Metadata) -> String {
    meta.len().to_string()
}

impl Task {
    pub fn archive_guard(&self) -> Option<&str> {
        self.guard.get().map(String::as_str)
    }
}

impl Job for Task {
    type Storage = Self;
    fn kind(&self) -> &str {
        &self.kind
    }
    fn review(&self) -> bool {
        self.review
    }
    fn private_media(&self) -> bool {
        self.private
    }
    fn path(&self) -> &str {
        &self.path
    }
    fn language(&self) -> &str {
        &self.language
    }
    fn duration(&self) -> f64 {
        self.duration
    }
    fn version(&self) -> &str {
        &self.version
    }
    fn root(&self) -> &str {
        &self.root
    }
    fn auto_fill(&self) -> bool {
        self.auto_fill
    }
    fn valid(&self) -> bool {
        fs::metadata(&self.path)
            .is_ok_and(|m| self.version.split(':').next() == Some(version(&m).as_str()))
    }
    fn auto_enabled(&self) -> bool {
        Path::new(&self.root)
            .join(".media-subscriptions-root")
            .is_file()
    }
    fn select(&self, guard: String) {
        let _ = self.guard.set(guard);
    }
}
impl Storage for Task {
    fn setting(_: &str) -> Option<String> {
        Some(
            CONFIG
                .try_with(|v| v.to_string())
                .unwrap_or_else(|_| "1".into()),
        )
    }

    fn version(meta: &fs::Metadata) -> String {
        version(meta)
    }
    fn private_number(stem: &str) -> Option<String> {
        (stem == "TST-001").then(|| stem.to_owned())
    }
    fn number_matches(stem: &str, code: &str) -> bool {
        stem.to_ascii_uppercase().contains(code)
    }
    fn private_enabled(root: &str) -> bool {
        root != "disabled"
    }
    async fn read(key: &str, limit: usize) -> Option<Vec<u8>> {
        CACHE
            .try_with(|c| c.borrow().get(key).filter(|v| v.len() <= limit).cloned())
            .ok()
            .flatten()
    }
    async fn store(key: &str, data: &[u8]) -> Work<()> {
        CACHE
            .try_with(|c| {
                c.borrow_mut().insert(key.into(), data.into());
            })
            .map_err(|_| "cache disabled")
    }
    async fn translate(root: &str, _: &str, cues: &mut [Cue]) -> Work<()> {
        if root == "failed" {
            return Err("failed");
        }
        if root == "translate" {
            for cue in cues {
                cue.text = "明天天气很好。".into();
            }
        }
        Ok(())
    }
}

pub(crate) const RESULTS: &str = r#"<table class="sub-table"><tr><td><a href="/subs/1/TST-001.html">TST-001</a></td></tr></table>"#;
pub(crate) const PAIR: &str = r#"<a id="download_ja" href="/subs/1/TST-001-ja.srt"></a><a id="download_zh-CN" href="/subs/1/TST-001-zh-CN.srt"></a>"#;
pub(crate) const ORIGINAL: &str = r#"<a id="download_ja" href="/subs/1/TST-001-ja.srt"></a>"#;

pub(crate) fn subtitles(text: &str) -> String {
    (0..9)
        .map(|i| {
            format!(
                "{}\n00:00:0{},000 --> 00:00:0{},750\n{text}\n\n",
                i + 1,
                i,
                i
            )
        })
        .collect()
}
