use super::{Candidate, Host, Scope, find, private::private_release};
use crate::{
    Cue, Work,
    discovery::{Job, Storage},
    language, providers,
};
use std::path::Path;

pub trait Resolver: Host {
    type Check: Send;
    fn can_verify_japanese(&mut self) -> impl Future<Output = bool> + Send;
    fn inspect_private(
        &mut self,
        original: bool,
        cues: &[Cue],
    ) -> impl Future<Output = Work<Option<Self::Check>>> + Send;
    fn accepts(&mut self, matched: bool) -> bool;
    fn track(cues: Vec<Cue>, check: Self::Check, matched: bool) -> Self::Track;
}

fn target_labels(locale: &str) -> Vec<&str> {
    let tag = language::tag(locale);
    let target = providers::target_language(locale);
    let mut labels = vec![tag];
    if tag != target {
        labels.push(target);
    }
    if language::chinese(locale) {
        for alias in ["zh", "zh-Hans", "zh-CN", "zh-Hant", "zh-TW", "zh-HK"] {
            if !labels.contains(&alias) {
                labels.push(alias);
            }
        }
    }
    labels
}

async fn named<H: Resolver>(
    t: &impl Job,
    labels: &[&str],
    target: bool,
    sources: &mut [providers::Source],
    host: &mut H,
) -> Work<Option<H::Track>> {
    let path = Path::new(t.path());
    // Try all local aliases before sending a basename outside the library.
    for source in sources {
        for label in labels {
            if !source.available() {
                break;
            }
            if !t.valid() {
                return Err("文件已变化");
            }
            if source.remote() {
                host.stage("下载并验收同名字幕").await?;
            }
            match source.read(path, label).await {
                Ok(Some(cues)) => {
                    if let Some(track) = host
                        .verify(
                            Candidate {
                                label: (*label).into(),
                                matched: target,
                                cues,
                                source: String::new(),
                            },
                            false,
                        )
                        .await?
                    {
                        return Ok(Some(track));
                    }
                }
                Ok(None) => {}
                Err(message) => host.skip(message),
            }
        }
    }
    Ok(None)
}

/// Exhaust all permitted sources before the host starts transcription.
pub async fn resolve<J: Job, H: Resolver>(
    t: &J,
    auto: bool,
    scope: Scope,
    local: Option<H::Track>,
    host: &mut H,
) -> Work<Option<(H::Track, String)>> {
    let sources = providers::job_sources(!t.private_media(), J::Storage::pacing()).await;
    resolve_from(t, auto, scope, local, host, sources).await
}

async fn resolve_from<J: Job, H: Resolver>(
    t: &J,
    auto: bool,
    scope: Scope,
    local: Option<H::Track>,
    host: &mut H,
    mut sources: Vec<providers::Source>,
) -> Work<Option<(H::Track, String)>> {
    host.stage("查找媒体库语言字幕").await?;
    let labels = target_labels(t.language());
    if let Some(track) = named(t, &labels, true, &mut sources, host).await? {
        return Ok(Some((track, "匹配同名字幕".into())));
    }
    if let Some((track, matched)) = private_release(t, host).await? {
        let source = if matched {
            "按番号下载匹配字幕"
        } else {
            "按番号下载日语字幕并翻译"
        };
        return Ok(Some((track, source.into())));
    }

    if let Some(result) = find(t, auto, scope, host).await? {
        return Ok(Some(result));
    }
    if let Some(track) = local {
        return Ok(Some((track, "字幕翻译".into())));
    }
    if scope == Scope::IncludeForeign {
        host.stage("查找可翻译的字幕").await?;
        let foreign: Vec<_> = [
            "ja", "en", "ko", "fr", "es", "de", "zh", "it", "pt", "ru", "th", "hi",
        ]
        .into_iter()
        .filter(|label| !labels.contains(label))
        .collect();
        if let Some(track) = named(t, &foreign, false, &mut sources, host).await? {
            return Ok(Some((track, "外语字幕下载翻译".into())));
        }
    }
    Ok(None)
}

#[cfg(test)]
#[path = "../../../tests/core/search/resolve.rs"]
mod tests;
