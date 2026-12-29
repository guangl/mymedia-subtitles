use super::{BAD, public};
use crate::{
    Work,
    providers::{Pacing, Sources},
};
use crate::{
    discovery::{Job, Storage},
    providers::UNAVAILABLE,
};
use reqwest::Url;
use serde_json::Value;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::timeout;

pub(super) struct Access {
    client: Sources,
    remaining: Duration,
}

fn allowed(t: &impl Job) -> bool {
    public(t) && t.valid() && (!t.auto_fill() || t.auto_enabled())
}

impl Access {
    pub(super) fn new(pacing: Arc<Pacing>) -> Work<Self> {
        Ok(Self {
            client: Sources::new()?.with_pacing(pacing),
            remaining: Duration::from_secs(24),
        })
    }

    pub(super) async fn json(&mut self, task: &impl Job, url: Url, limit: usize) -> Work<Value> {
        serde_json::from_slice(&self.get(task, url, limit).await?).map_err(|_| BAD)
    }

    pub(super) async fn get<T: Job>(&mut self, task: &T, url: Url, limit: usize) -> Work<Vec<u8>> {
        if !allowed(task) {
            return Err(UNAVAILABLE);
        }
        if let Some(bytes) = T::Storage::read(url.as_str(), limit).await {
            return Ok(bytes);
        }
        let start = Instant::now();
        let result = timeout(
            self.remaining,
            self.client.archive(url, limit, || allowed(task)),
        )
        .await;
        self.remaining = self.remaining.saturating_sub(start.elapsed());
        result.unwrap_or(Err(UNAVAILABLE))
    }

    pub(super) async fn early(&self, url: Url, limit: usize) -> Work<Vec<u8>> {
        self.client.archive(url, limit, || true).await
    }
}
