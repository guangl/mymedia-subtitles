//! Authorized, request-scoped translation. Only the host publishes files.
use crate::mymedia::subtitles::v1::LookupRequest;
use connectrpc::ConnectError;
use serde::Deserialize;
use serde_json::json;
use std::{env, time::Duration};
use subtitle_core::{
    captions::validate_translation,
    parse,
    providers::{self, Track, target_language},
    render_text, subtitle_text,
};

#[cfg(test)]
#[path = "../tests/unit/download.rs"]
mod tests;

type Result<T> = std::result::Result<T, ConnectError>;

pub(super) struct Output;

fn setting(name: &str) -> Result<String> {
    env::var(name)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| ConnectError::failed_precondition("字幕服务未启用该功能"))
}

impl Output {
    pub(super) fn request(
        input: &LookupRequest,
        authorization: Option<&[u8]>,
    ) -> Result<Option<Self>> {
        if !input.destination.is_empty() {
            return Err(ConnectError::invalid_argument("请在主服务配置字幕导出"));
        }
        if !input.translate {
            return Ok(None);
        }
        let secret = setting("MYMEDIA_SUBTITLES_OUTPUT_TOKEN")?;
        if authorization != Some(format!("Bearer {secret}").as_bytes()) {
            return Err(ConnectError::unauthenticated("字幕翻译未授权"));
        }
        Ok(Some(Self))
    }

    pub(super) async fn finish(self, input: &LookupRequest, tracks: &mut [Track]) -> Result<bool> {
        // Lookup sorts native candidates ahead of foreign candidates.
        let Some(best) = tracks.first_mut() else {
            return Ok(false);
        };
        let mut translated = false;
        if !best.matched && input.translate {
            let url = setting("MYMEDIA_TRANSLATION_URL")?;
            let token = setting("MYMEDIA_TRANSLATION_TOKEN")?;
            best.srt = translate(input, &best.srt, &url, &token).await?;
            best.matched = true;
            best.label = target_language(&input.language).to_owned();
            translated = true;
        }
        Ok(translated)
    }
}

#[derive(Deserialize)]
struct Reply {
    translations: Vec<String>,
}

async fn translate(input: &LookupRequest, srt: &str, url: &str, token: &str) -> Result<String> {
    let mut cues = parse(srt.as_bytes()).map_err(ConnectError::invalid_argument)?;
    let client = providers::client().map_err(ConnectError::unavailable)?;
    let endpoint = format!(
        "{}/mymedia.translation.v1.TranslationService/Translate",
        url.trim_end_matches('/')
    );
    let failed = || ConnectError::unavailable("字幕翻译未完成");
    for batch in cues.chunks_mut(12) {
        let texts = batch.iter().map(|cue| cue.text.clone()).collect::<Vec<_>>();
        let mut request = json!({"targetLanguage":target_language(&input.language),"subtitle":true,"texts":texts});
        if let Some(n) = input.retries {
            request["retries"] = json!(n);
        }
        let mut response = client
            .post(&endpoint)
            .bearer_auth(token)
            .header("Connect-Protocol-Version", "1")
            .timeout(Duration::from_secs(85))
            .json(&request)
            .send()
            .await
            .map_err(|_| failed())?;
        if !response.status().is_success() {
            return Err(failed());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| failed())? {
            if body.len() + chunk.len() > 512 * 1024 {
                return Err(failed());
            }
            body.extend_from_slice(&chunk);
        }
        let reply: Reply = serde_json::from_slice(&body).map_err(|_| failed())?;
        validate_translation(&texts, &reply.translations).map_err(ConnectError::data_loss)?;
        for (cue, text) in batch.iter_mut().zip(reply.translations) {
            cue.text = text;
        }
    }
    if !subtitle_text::dialogue(&cues, &input.language, true) {
        return Err(ConnectError::data_loss("译文语言不匹配"));
    }
    render_text(&cues, input.duration, 0).map_err(ConnectError::data_loss)
}
