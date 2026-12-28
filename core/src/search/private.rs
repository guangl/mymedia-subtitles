use super::Resolver;
use crate::{
    Work,
    discovery::{Job, subtitlecat},
    language,
};

pub(super) async fn private_release<H: Resolver>(
    t: &impl Job,
    host: &mut H,
) -> Work<Option<(H::Track, bool)>> {
    if !subtitlecat::opt_in(t) || !host.can_verify_japanese().await {
        return Ok(None);
    }
    host.stage("按番号查找并核对字幕").await?;
    if let Some(candidates) = subtitlecat::cached(t).await {
        for (original, cues) in candidates {
            let check = if let Some(ja) = original {
                host.inspect_private(true, &ja).await?
            } else {
                host.inspect_private(false, &cues).await?
            };
            if let Some(check) = check {
                return Ok(Some((H::track(cues, check, true), true)));
            }
        }
    }
    let mut search = match subtitlecat::Search::new(t).await {
        Ok(Some(search)) => search,
        Ok(None) => return Ok(None),
        Err(reason) => {
            host.skip(reason);
            return Ok(None);
        }
    };
    let mut fallback = None;
    let japanese = language::tag(t.language()) == "ja";
    while search.has_next() {
        host.stage("下载并验收备选字幕").await?;
        let edition = match search.next(t).await {
            Ok(candidate) => candidate,
            Err(reason) => {
                host.skip(reason);
                continue;
            }
        };
        if !edition.has_target() && !host.accepts(japanese) {
            continue;
        }
        host.stage("读取同版日语字幕").await?;
        let original = match search.original(t, &edition).await {
            Ok(original) => original,
            Err(reason) => {
                host.skip(reason);
                continue;
            }
        };
        host.stage("核对日语字幕与多段原声").await?;
        let Some(check) = host.inspect_private(true, &original).await? else {
            continue;
        };
        host.stage("核对同版目标语言字幕").await?;
        let localized = search.localized(t, edition, &original).await;
        let matched = localized.is_some() || japanese;
        if !host.accepts(matched) {
            continue;
        }
        let cues = localized.unwrap_or(original);
        let track = (H::track(cues, check, matched), matched);
        if matched {
            return Ok(Some(track));
        }
        if fallback.is_none() {
            fallback = Some(track);
        }
    }
    Ok(fallback)
}

#[cfg(test)]
#[path = "../../../tests/core/search/private.rs"]
mod tests;
