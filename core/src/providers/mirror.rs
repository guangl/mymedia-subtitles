use super::{Sources, UNAVAILABLE, body};
use crate::{Cue, Work, parse};
use reqwest::{StatusCode, Url};
use std::time::{Duration, Instant};

pub struct Mirror {
    pub(super) sources: Sources,
    base: Url,
    remaining: Duration,
}

pub fn mirrors(primary: Option<&str>, others: Option<&str>, budget: Duration) -> Vec<Mirror> {
    let mut mirrors = Vec::new();
    for base in primary
        .into_iter()
        .chain(others.unwrap_or_default().split_whitespace())
    {
        let Ok(mut url) = Url::parse(base) else {
            continue;
        };
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            continue;
        }
        url.path_segments_mut()
            .expect("HTTP URLs have a path")
            .pop_if_empty();
        if !mirrors.contains(&url) {
            mirrors.push(url);
            if mirrors.len() == 3 {
                break;
            }
        }
    }
    let count = mirrors.len();
    mirrors
        .into_iter()
        .filter_map(|base| {
            Some(Mirror {
                sources: Sources::new().ok()?,
                base,
                remaining: budget / count as u32,
            })
        })
        .collect()
}

impl Mirror {
    pub fn available(&self) -> bool {
        !self.remaining.is_zero()
    }

    pub async fn read(&mut self, name: &str) -> Work<Option<Vec<Cue>>> {
        if !self.available() {
            return Ok(None);
        }
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("HTTP URLs have a path")
            .pop_if_empty()
            .push(name);
        let start = Instant::now();
        let request = self
            .sources
            .http
            .get(url)
            .timeout(self.remaining.min(Duration::from_secs(12)));
        let result = match self.sources.send(request).await {
            Ok(response) if response.status() == StatusCode::NOT_FOUND => Ok(None),
            Ok(response) if matches!(response.status().as_u16(), 401 | 403 | 429) => {
                self.remaining = Duration::ZERO;
                Err(UNAVAILABLE)
            }
            Ok(response)
                if response.status().is_server_error()
                    || response.status() == StatusCode::REQUEST_TIMEOUT =>
            {
                Err(UNAVAILABLE)
            }
            Ok(response) => body(response).await.and_then(|raw| parse(&raw)).map(Some),
            Err(_) => {
                self.remaining = Duration::ZERO;
                Err(UNAVAILABLE)
            }
        };
        self.remaining = self.remaining.saturating_sub(start.elapsed());
        result
    }
}
