use super::{
    AGENT, Sources, UNAVAILABLE, bounded,
    rate::{Limit, SPACING},
};
use crate::{
    Work,
    archive::{BAD, mirror},
};
use reqwest::{Url, header};
use std::time::Duration;

static LIMIT: Limit = Limit::new(SPACING);

impl Sources {
    pub async fn archive(
        &self,
        mut url: Url,
        limit: usize,
        allowed: impl Fn() -> bool,
    ) -> Work<Vec<u8>> {
        let mut redirected = false;
        loop {
            LIMIT.permit().await?;
            if !allowed() {
                return Err(UNAVAILABLE);
            }
            let request = self
                .http
                .get(url.clone())
                .header(header::USER_AGENT, AGENT)
                .timeout(Duration::from_secs(9));
            let response = self.send(request).await?;
            LIMIT.check(&response)?;
            match response.status().as_u16() {
                200 => return bounded(response, limit, BAD).await,
                301 | 302 | 303 | 307 | 308 => {
                    if redirected {
                        return Err(UNAVAILABLE);
                    }
                    let location = response
                        .headers()
                        .get(header::LOCATION)
                        .and_then(|v| v.to_str().ok());
                    url = location.and_then(|s| mirror(&url, s)).ok_or(BAD)?;
                    redirected = true;
                }
                404 | 410 => return Err(BAD),
                _ => return Err(UNAVAILABLE),
            }
        }
    }
}
