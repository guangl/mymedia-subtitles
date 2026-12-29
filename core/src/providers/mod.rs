//! Source access for hosts that can supply fingerprints or authorized public IDs.
//! No file paths, database handles or network endpoints are accepted by the RPC.
use crate::Work;
use rate::{Limit, SPACING};
use reqwest::{Client, RequestBuilder, Response, redirect::Policy};
use std::{env, sync::Arc, time::Duration};

pub use local::{
    BUSY, REJECTED, Source, TRANSCRIPTION_FAILED, local, named_sources, sources, target_language,
};
pub use lookup::{Fingerprints, Track};
pub use mirror::{Mirror, mirrors};
pub use open::OpenSubtitles;
pub use subtitlecat::subtitlecat_query;

mod archive;
mod local;
#[cfg(test)]
#[path = "../../../tests/core/providers/local.rs"]
mod local_tests;
mod lookup;
mod mirror;
pub mod open;
mod rate;
mod shooter;
mod subtitlecat;
#[cfg(test)]
#[path = "../../../tests/core/providers/tests.rs"]
pub(crate) mod tests;

pub const UNAVAILABLE: &str = "暂未找到可用字幕，请检查下载源或配置本地 Whisper 转写";
const MAX: usize = 4 * 1024 * 1024;
const AGENT: &str = concat!("MyMedia v", env!("CARGO_PKG_VERSION"));

/// The host shares pacing across jobs. Independent lookups get a fresh scope.
pub struct Pacing {
    shooter: Limit,
    archive: Limit,
}
impl Default for Pacing {
    fn default() -> Self {
        Self {
            shooter: Limit::new(SPACING),
            archive: Limit::new(SPACING),
        }
    }
}
impl Pacing {
    pub async fn before_remote_lookup(&self) -> Work<()> {
        self.shooter.permit().await
    }
}

pub struct Sources {
    pacing: Arc<Pacing>,
    http: Client,
    #[cfg(test)]
    fixture: Option<tests::Fixture>,
}

impl Sources {
    pub(crate) fn with_pacing(mut self, pacing: Arc<Pacing>) -> Self {
        self.pacing = pacing;
        self
    }

    pub fn new() -> Work<Self> {
        let http = client()?;
        Ok(Self {
            http,
            pacing: Arc::default(),
            #[cfg(test)]
            fixture: tests::fixture(),
        })
    }

    async fn send(&self, request: RequestBuilder) -> Work<Response> {
        #[cfg(test)]
        if let Some(mock) = &self.fixture {
            return mock.respond(request);
        }
        request.send().await.map_err(|_| UNAVAILABLE)
    }
}

async fn bounded(mut response: Response, limit: usize, bad: &'static str) -> Work<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(bad);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| UNAVAILABLE)? {
        if chunk.len() > limit - bytes.len() {
            return Err(bad);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn body(response: Response) -> Work<Vec<u8>> {
    if !response.status().is_success() {
        return Err("字幕或翻译服务请求失败，请核对地址、授权和额度");
    }
    bounded(response, MAX, "服务返回内容过大").await
}

fn setting(key: &str) -> Option<String> {
    env::var(key).ok().filter(|s| !s.trim().is_empty())
}

pub fn client() -> Work<Client> {
    Client::builder()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(45))
        .no_proxy()
        .build()
        .or(Err("无法初始化服务连接"))
}

pub fn recovery(automatic: bool, review: bool, error: &str) -> Option<(bool, String)> {
    if !automatic || review {
        return None;
    }
    match error {
        BUSY => Some((true, "翻译服务暂不可用，稍后自动重试".to_owned())),
        UNAVAILABLE | REJECTED | TRANSCRIPTION_FAILED => {
            Some((false, format!("{error}，稍后自动查找其他字幕")))
        }
        _ => None,
    }
}
