//! Host-owned access checks are reevaluated before every outbound request.
//! No local file path, library key, lease or storage handle enters a provider request.
use crate::providers::Pacing;
use crate::{Cue, Work};
use serde_json::Value;
use std::{fs::Metadata, sync::Arc};

pub mod archive;
pub mod shooter;
pub mod subtitlecat;

pub trait Job: Sync {
    type Storage: Storage;
    fn kind(&self) -> &str;
    fn review(&self) -> bool;
    fn private_media(&self) -> bool;
    fn path(&self) -> &str;
    fn language(&self) -> &str;
    fn duration(&self) -> f64;
    fn version(&self) -> &str;
    fn root(&self) -> &str;
    fn auto_fill(&self) -> bool;
    fn valid(&self) -> bool;
    fn auto_enabled(&self) -> bool;
    fn select(&self, guard: String);
}

pub trait Storage: Sync {
    fn pacing() -> Arc<Pacing> {
        Arc::default()
    }
    fn setting(key: &str) -> Option<String>;
    fn version(meta: &Metadata) -> String;
    fn private_number(stem: &str) -> Option<String>;
    fn number_matches(stem: &str, code: &str) -> bool;
    fn private_enabled(root: &str) -> bool;
    fn read(key: &str, limit: usize) -> impl Future<Output = Option<Vec<u8>>> + Send;
    fn store(key: &str, data: &[u8]) -> impl Future<Output = Work<()>> + Send;
    fn translate(
        root: &str,
        locale: &str,
        cues: &mut [Cue],
    ) -> impl Future<Output = Work<()>> + Send;
}

pub struct Prefetch<'a> {
    pub kind: &'a str,
    pub provider: &'a str,
    pub id: &'a str,
    pub season: u64,
    pub language: &'a str,
    pub root: &'a str,
}

pub async fn prepare<S: Storage>(
    w: Prefetch<'_>,
    fields: Option<&Value>,
    episode: u64,
) -> Work<&'static str> {
    if w.kind == "av" {
        subtitlecat::prepare::<S>(&w).await
    } else if S::setting("MYMEDIA_AUTO_SUBTITLE_SOURCES").is_some_and(|v| v != "1") {
        Ok("未开启在线字幕")
    } else if let Some(fields) = fields {
        archive::prepare::<S>(&w, fields, episode).await
    } else {
        Ok("等待作品资料")
    }
}

#[cfg(test)]
#[path = "../../../tests/core/discovery/job.rs"]
pub(crate) mod job;
