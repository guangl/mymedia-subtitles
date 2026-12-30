//! Optional exact-number lookup for tagged private libraries. The switch is
//! independent of local caption processing. Do not send paths or actor names.
use super::{Job, Prefetch, Storage};
use crate::language;
use crate::providers;
use crate::providers::{Sources, subtitlecat_query};
use crate::subtitlecat::{self, INVALID, MAX_EDITIONS, candidates, links, plausible, translation};
use crate::{
    Cue, Work,
    timing::{speech::SECONDS, within},
};
use regex::Regex;
use reqwest::Url;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    path::Path,
    sync::LazyLock,
    time::{Duration, Instant},
};

const UNAVAILABLE: &str = providers::UNAVAILABLE;

pub struct Edition {
    japanese: Url,
    target: Option<Url>,
}

impl Edition {
    pub fn has_target(&self) -> bool {
        self.target.is_some()
    }
}

pub struct Search {
    client: Sources,
    budget: Duration,
    pages: VecDeque<Url>,
    language: &'static str,
}

pub fn identifier<S: Storage>(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    let code = S::private_number(stem)?;
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Z]{2,8}-[0-9]{3,6}$").unwrap());
    NUMBER.is_match(&code).then_some(code)
}

pub fn opt_in<T: Job>(t: &T) -> bool {
    t.private_media()
        && t.auto_fill()
        && t.duration() >= 3. * f64::from(SECONDS)
        && t.auto_enabled()
        && T::Storage::setting("MYMEDIA_PRIVATE_SUBTITLECAT").as_deref() == Some("1")
        && Path::new(t.path()).parent() == Some(Path::new(t.root()))
        && t.valid()
}

pub fn pages<S: Storage>(bytes: &[u8], code: &str) -> Work<VecDeque<Url>> {
    subtitlecat::pages(bytes, code, S::number_matches)
}

impl Search {
    pub async fn new<T: Job>(t: &T) -> Work<Option<Self>> {
        if !opt_in(t) {
            return Ok(None);
        }
        let Some(code) = identifier::<T::Storage>(Path::new(t.path())) else {
            return Ok(None);
        };
        let Some((url, label)) = subtitlecat_query(&code, t.language()) else {
            return Ok(None);
        };
        let mut search = Self {
            client: Sources::new()?.with_pacing(T::Storage::pacing()),
            budget: Duration::from_secs(35),
            pages: VecDeque::new(),
            language: label,
        };
        let html = search.read(t, url).await?;
        search.pages = pages::<T::Storage>(&html, &code)?;
        Ok(Some(search))
    }

    async fn read(&mut self, t: &impl Job, url: Url) -> Work<Vec<u8>> {
        if self.budget.is_zero() || !opt_in(t) {
            self.pages.clear();
            return Err(UNAVAILABLE);
        }
        let started = Instant::now();
        let data = self
            .client
            .subtitlecat(url, self.budget.min(Duration::from_secs(10)))
            .await;
        if matches!(data, Err(UNAVAILABLE)) {
            self.pages.clear();
        }
        self.budget = self.budget.saturating_sub(started.elapsed());
        data
    }

    pub fn has_next(&self) -> bool {
        !self.pages.is_empty()
    }

    pub async fn next(&mut self, t: &impl Job) -> Work<Edition> {
        let page = self.pages.pop_front().ok_or(UNAVAILABLE)?;
        let raw = self.read(t, page.clone()).await?;
        let (japanese, target) = links(&raw, &page, self.language)?;
        Ok(Edition { japanese, target })
    }

    pub async fn original(&mut self, t: &impl Job, edition: &Edition) -> Work<Vec<Cue>> {
        let japanese = crate::parse(&self.read(t, edition.japanese.clone()).await?)?;
        if !within(&japanese, t.duration(), 0) || !plausible(&japanese, "ja") {
            return Err(INVALID);
        }
        Ok(japanese)
    }

    pub async fn localized(
        &mut self,
        t: &impl Job,
        edition: Edition,
        source: &[Cue],
    ) -> Option<Vec<Cue>> {
        // A broken translation does not invalidate its Japanese source.
        let raw = self.read(t, edition.target?).await.ok()?;
        let target = crate::parse(&raw).ok()?;
        translation(source, &target, t.language()).then_some(target)
    }
}

fn key(code: &str, locale: &str) -> String {
    format!("subtitlecat:{code}:{locale}")
}
pub(super) async fn prepare<S: Storage>(w: &Prefetch<'_>) -> Work<&'static str> {
    let code = w.id;
    let locale = w.language;
    if S::setting("MYMEDIA_PRIVATE_SUBTITLECAT").as_deref() != Some("1")
        || !S::private_enabled(w.root)
        || identifier::<S>(Path::new(&format!("{code}.mp4"))).as_deref() != Some(code)
    {
        return Ok("未启用按番号查询或番号不受支持");
    }
    let (url, label) = subtitlecat_query(code, locale).ok_or(INVALID)?;
    let client = Sources::new()?.with_pacing(S::pacing());
    let timeout = Duration::from_secs(12);
    let urls = pages::<S>(&client.subtitlecat(url, timeout).await?, code)?;
    if urls.is_empty() {
        return Ok("未找到同番号字幕，入库后复查");
    }
    let mut pack = vec![];
    let mut fallback = None;
    for page in urls {
        let Ok(html) = client.subtitlecat(page.clone(), timeout).await else {
            continue;
        };
        let Ok((ja, other)) = candidates(&html, &page, label) else {
            continue;
        };
        let (source, target) = tokio::join!(
            client.subtitlecat_track(ja, "ja"),
            client.subtitlecat_track(other, locale)
        );
        let target = if label == "ja" {
            source.clone()
        } else {
            target
        };
        if let Some(cues) = target
            && source
                .as_ref()
                .is_none_or(|org| label == "ja" || translation(org, &cues, locale))
        {
            let raw = crate::render_text(&cues, 21600., 0)?;
            let original = source
                .as_ref()
                .and_then(|s| crate::render_text(s, 21600., 0).ok());
            pack.push(json!({"ja":original,"target":raw}));
        } else if fallback.is_none() {
            fallback = source;
        }
    }
    if pack.is_empty()
        && let Some(source) = fallback
    {
        let raw = crate::render_text(&source, 21600., 0)?;
        S::store(&format!("original:{}", key(code, locale)), raw.as_bytes())
            .await
            .map_err(|_| INVALID)?;
        let mut target = source.clone();
        if S::translate(w.root, locale, &mut target).await.is_err()
            || !translation(&source, &target, locale)
        {
            return Ok("已缓存原文，翻译待重试");
        }
        pack.push(json!({"ja":raw,"target":crate::render_text(&target,21600.,0)?}));
    }
    store_pack::<S>(code, locale, &pack).await
}

async fn store_pack<S: Storage>(code: &str, locale: &str, pack: &[Value]) -> Work<&'static str> {
    if pack.is_empty() {
        return Err(INVALID);
    }
    let bytes = serde_json::to_vec(pack).map_err(|_| INVALID)?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err(INVALID);
    }
    S::store(&key(code, locale), &bytes)
        .await
        .map_err(|_| "字幕缓存写入失败")?;
    Ok("已缓存，待校时")
}

pub async fn cached<T: Job>(t: &T) -> Option<Vec<(Option<Vec<Cue>>, Vec<Cue>)>> {
    if !opt_in(t) {
        return None;
    }
    let code = identifier::<T::Storage>(Path::new(t.path()))?;
    let raw = T::Storage::read(&key(&code, t.language()), 16 * 1024 * 1024).await?;
    let pack: Vec<Value> = serde_json::from_slice(&raw).ok()?;
    Some(
        pack.iter()
            .take(MAX_EDITIONS)
            .filter_map(|item| {
                let cues = crate::parse(item["target"].as_str()?.as_bytes()).ok()?;
                if !plausible(&cues, t.language()) || !within(&cues, t.duration(), 0) {
                    return None;
                }
                let original = if item["ja"].is_null() {
                    None
                } else {
                    let ja = crate::parse(item["ja"].as_str()?.as_bytes()).ok()?;
                    if !plausible(&ja, "ja")
                        || (language::tag(t.language()) != "ja"
                            && !translation(&ja, &cues, t.language()))
                    {
                        return None;
                    }
                    Some(ja)
                };
                Some((original, cues))
            })
            .collect(),
    )
}

#[cfg(test)]
#[path = "../../../tests/core/discovery/subtitlecat/tests.rs"]
mod tests;
