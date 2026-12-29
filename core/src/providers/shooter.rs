use super::{Sources, UNAVAILABLE, body, bounded};
use crate::{
    Work,
    shooter::{API, BAD, Ticket, tickets},
};
use reqwest::{Response, StatusCode};
use std::{collections::VecDeque, time::Duration};

const REQUEST: Duration = Duration::from_secs(10);
const MAX_REPLY: usize = 64 * 1024;

// Only the debug executable can route the fixed Shooter API to a loopback
// fixture. Ticket validation still uses the real source and query syntax.
fn endpoint(url: &str) -> String {
    #[cfg(debug_assertions)]
    if let Some(port) = std::env::var("MYMEDIA_TEST_SHOOTER_PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
        && let Some(query) = url.strip_prefix(API)
    {
        return format!("http://127.0.0.1:{port}/shooter{query}");
    }
    url.to_owned()
}

impl Sources {
    fn checked(&self, response: Response) -> Work<Response> {
        self.pacing.shooter.check(&response)?;
        match response.status() {
            StatusCode::OK => Ok(response),
            status if status.is_server_error() || status == StatusCode::REQUEST_TIMEOUT => {
                Err(UNAVAILABLE)
            }
            _ => Err(BAD),
        }
    }

    pub async fn shooter_lookup(
        &self,
        hash: &str,
        label: &str,
        allowed: impl FnOnce() -> bool,
    ) -> Work<Option<VecDeque<Ticket>>> {
        self.pacing.shooter.permit().await?;
        if !allowed() {
            return Ok(None);
        }
        let fields = [
            ("filehash", hash),
            ("pathinfo", "video.mkv"),
            ("format", "json"),
            ("lang", if label == "zh" { "chn" } else { "eng" }),
        ];
        let request = self.http.post(endpoint(API)).form(&fields).timeout(REQUEST);
        let response = self.checked(self.send(request).await?)?;
        tickets(&bounded(response, MAX_REPLY, BAD).await?).map(Some)
    }

    pub async fn shooter_download(
        &self,
        ticket: &Ticket,
        allowed: impl FnOnce() -> bool,
    ) -> Work<Option<Vec<u8>>> {
        self.pacing.shooter.permit().await?;
        if !allowed() {
            return Ok(None);
        }
        let request = self
            .http
            .get(endpoint(ticket.url.as_str()))
            .timeout(REQUEST);
        body(self.checked(self.send(request).await?)?)
            .await
            .map(Some)
    }
}

#[cfg(all(test, debug_assertions))]
#[path = "../../../tests/core/providers/shooter.rs"]
mod tests;
