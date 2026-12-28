use super::{
    Sources, UNAVAILABLE, body, bounded,
    rate::{Limit, SPACING},
};
use crate::{
    Work,
    shooter::{API, BAD, Ticket, tickets},
};
use reqwest::{Response, StatusCode};
use std::{collections::VecDeque, time::Duration};

const REQUEST: Duration = Duration::from_secs(10);
const MAX_REPLY: usize = 64 * 1024;
static LIMIT: Limit = Limit::new(SPACING);

fn checked(response: Response) -> Work<Response> {
    LIMIT.check(&response)?;
    match response.status() {
        StatusCode::OK => Ok(response),
        status if status.is_server_error() || status == StatusCode::REQUEST_TIMEOUT => {
            Err(UNAVAILABLE)
        }
        _ => Err(BAD),
    }
}

impl Sources {
    pub async fn shooter_lookup(
        &self,
        hash: &str,
        label: &str,
        allowed: impl FnOnce() -> bool,
    ) -> Work<Option<VecDeque<Ticket>>> {
        LIMIT.permit().await?;
        if !allowed() {
            return Ok(None);
        }
        let fields = [
            ("filehash", hash),
            ("pathinfo", "video.mkv"),
            ("format", "json"),
            ("lang", if label == "zh" { "chn" } else { "eng" }),
        ];
        let request = self.http.post(API).form(&fields).timeout(REQUEST);
        let response = checked(self.send(request).await?)?;
        tickets(&bounded(response, MAX_REPLY, BAD).await?).map(Some)
    }

    pub async fn shooter_download(
        &self,
        ticket: &Ticket,
        allowed: impl FnOnce() -> bool,
    ) -> Work<Option<Vec<u8>>> {
        LIMIT.permit().await?;
        if !allowed() {
            return Ok(None);
        }
        let request = self.http.get(ticket.url.clone()).timeout(REQUEST);
        body(checked(self.send(request).await?)?).await.map(Some)
    }
}
