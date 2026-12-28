//! One instance per subtitle provider. Share pacing across worker lanes,
//! but never make an unrelated site wait for another site's refusal.
use super::UNAVAILABLE;
use crate::Work;
use reqwest::{Response, header};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::time::sleep;

#[cfg(test)]
#[path = "../../../tests/core/providers/rate.rs"]
mod tests;

// Offline fixtures share the same pacing logic at a shorter interval so
// parallel tests stay below the provider's per-request deadline.
#[cfg(test)]
pub(super) const SPACING: Duration = Duration::from_millis(10);
#[cfg(not(test))]
pub(super) const SPACING: Duration = Duration::from_secs(1);

pub(super) struct Limit {
    interval: Duration,
    next: Mutex<Option<Instant>>,
}

impl Limit {
    pub(super) const fn new(interval: Duration) -> Self {
        Self {
            interval,
            next: Mutex::new(None),
        }
    }

    pub(super) async fn permit(&self) -> Work<()> {
        loop {
            let wait = {
                let mut next = self.next.lock().map_err(|_| UNAVAILABLE)?;
                let now = Instant::now();
                let wait = next.map_or(Duration::ZERO, |at| at.saturating_duration_since(now));
                if wait.is_zero() {
                    *next = Some(now + self.interval);
                    return Ok(());
                }
                wait
            };
            // Only wait for normal spacing. Let a different provider handle a
            // denial, and recheck after waking in case a peer just received one.
            if wait > self.interval {
                return Err(UNAVAILABLE);
            }
            sleep(wait).await;
        }
    }

    pub(super) fn check(&self, response: &Response) -> Work<()> {
        if !matches!(response.status().as_u16(), 401 | 403 | 429 | 503) {
            return Ok(());
        }
        let seconds = response
            .headers()
            .get(header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok()?.parse::<u64>().ok())
            .unwrap_or(60)
            .clamp(60, 3600);
        let mut next = self.next.lock().map_err(|_| UNAVAILABLE)?;
        *next = (*next).max(Some(Instant::now() + Duration::from_secs(seconds)));
        Err(UNAVAILABLE)
    }
}
