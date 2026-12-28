use super::{Sources, UNAVAILABLE, body};
use crate::{
    Cue, Work, language, parse,
    subtitlecat::{ORIGIN, plausible},
};
use reqwest::Url;
use std::time::Duration;

pub fn subtitlecat_query(code: &str, locale: &str) -> Option<(Url, &'static str)> {
    let label = match language::tag(locale) {
        "zh" => "zh-CN",
        "zh-Hant" => "zh-TW",
        "" => return None,
        tag => tag,
    };
    let mut url = Url::parse(ORIGIN).unwrap();
    url.set_path("/index.php");
    url.query_pairs_mut().append_pair("search", code);
    Some((url, label))
}

impl Sources {
    pub async fn subtitlecat(&self, url: Url, timeout: Duration) -> Work<Vec<u8>> {
        let response = self.send(self.http.get(url).timeout(timeout)).await?;
        if matches!(response.status().as_u16(), 401 | 403 | 429) {
            return Err(UNAVAILABLE);
        }
        body(response).await
    }

    pub async fn subtitlecat_track(&self, url: Option<Url>, language: &str) -> Option<Vec<Cue>> {
        let body = self.subtitlecat(url?, Duration::from_secs(12)).await.ok()?;
        let cues = parse(&body).ok()?;
        plausible(&cues, language).then_some(cues)
    }
}
