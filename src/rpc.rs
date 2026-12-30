use crate::mymedia::subtitles::v1::{
    LookupRequest, LookupResponse, MaterialRequest, MaterialResponse, RenderRequest,
    RenderResponse, SubtitlesService, Track,
};
use connectrpc::{ConnectError, RequestContext, Response, ServiceRequest, ServiceResult};
use std::env;
use subtitle_core::providers::{self, Fingerprints, UNAVAILABLE};
use subtitle_core::{Cue, parse, render_text};

pub(super) struct Service;
#[allow(refining_impl_trait)]
impl SubtitlesService for Service {
    async fn material(
        &self,
        ctx: RequestContext,
        r: ServiceRequest<'_, MaterialRequest>,
    ) -> ServiceResult<MaterialResponse> {
        let token = env::var("MYMEDIA_SUBTITLES_TOKEN").unwrap_or_default();
        if token.len() < 16
            || ctx.header("authorization").map(|v| v.as_bytes())
                != Some(format!("Bearer {token}").as_bytes())
        {
            return Err(ConnectError::unauthenticated("字幕服务令牌无效"));
        }
        let query: providers::material::Query =
            serde_json::from_str(&r.to_owned_message().query_json)
                .map_err(|_| ConnectError::invalid_argument("无效字幕查询"))?;
        let data = query
            .load()
            .await
            .map_err(|e| {
                if e == providers::material::BLOCKED {
                    ConnectError::resource_exhausted(e)
                } else {
                    lookup_error(e)
                }
            })?
            .ok_or_else(|| ConnectError::not_found("未找到字幕"))?;
        Response::ok(MaterialResponse {
            data,
            ..Default::default()
        })
    }

    async fn lookup(
        &self,
        _: RequestContext,
        request: ServiceRequest<'_, LookupRequest>,
    ) -> ServiceResult<LookupResponse> {
        let input = request.to_owned_message();
        // Reject legacy side-effect requests explicitly, including old clients.
        if !input.destination.is_empty() || input.translate || input.retries.is_some() {
            return Err(ConnectError::invalid_argument(
                "请在主服务配置字幕导出、翻译和重试",
            ));
        }
        let query = Fingerprints {
            open: &input.opensubtitles_hash,
            shooter: &input.shooter_hash,
            size: input.size,
            language: &input.language,
            allow_foreign: input.allow_foreign,
            duration: input.duration,
        };
        let key = env::var("MYMEDIA_OPENSUBTITLES_API_KEY").ok();
        let candidates = query.lookup(key).await.map_err(lookup_error)?;
        Response::ok(LookupResponse {
            candidates: candidates.into_iter().map(track).collect(),
            ..Default::default()
        })
    }

    async fn render(
        &self,
        _: RequestContext,
        request: ServiceRequest<'_, RenderRequest>,
    ) -> ServiceResult<RenderResponse> {
        let input = request.to_owned_message();
        let cues = if input.cues.is_empty() {
            parse(input.srt.as_bytes()).map_err(ConnectError::invalid_argument)?
        } else {
            if !input.srt.is_empty() {
                return Err(ConnectError::invalid_argument(
                    "请仅提交 srt 或 cues 中的一项",
                ));
            }
            input
                .cues
                .into_iter()
                .map(|cue| Cue {
                    start: cue.start_ms,
                    end: cue.end_ms,
                    text: cue.text,
                })
                .collect()
        };
        let srt = render_text(&cues, input.duration, input.offset_ms)
            .map_err(ConnectError::invalid_argument)?;
        Response::ok(RenderResponse {
            srt,
            count: cues.len() as u32,
            ..Default::default()
        })
    }
}

pub(super) fn lookup_error(reason: &'static str) -> ConnectError {
    match reason {
        UNAVAILABLE => ConnectError::unavailable(reason),
        _ => ConnectError::invalid_argument(reason),
    }
}

pub(super) fn track(result: providers::Track) -> Track {
    Track {
        srt: result.srt,
        label: result.label,
        matched: result.matched,
        source: result.source.into(),
        ..Default::default()
    }
}
