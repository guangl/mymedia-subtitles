use crate::{Cue, Work, valid_text};
use regex::Regex;
use std::sync::LazyLock;

pub fn validate_translation(source: &[String], translated: &[String]) -> Work<()> {
    if source.len() != translated.len() {
        return Err("字幕译文数量与原文不一致");
    }
    for (source, text) in source.iter().zip(translated) {
        if !valid_text(text) {
            return Err(
                "字幕译文为空、过长或含换行和时间码。请让翻译服务逐条返回不超过 4000 字节的单行文本",
            );
        }
        if !same_markup(source, text) {
            return Err("字幕译文改动了样式标签。请检查翻译服务是否按原顺序保留 HTML 和 ASS 标记");
        }
    }
    Ok(())
}

// External translation services may drop or reorder HTML and ASS controls.
fn same_markup(source: &str, translated: &str) -> bool {
    static MARKUP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)</?(?:i|u|b|font|s|br)\b[^>]*>|\{\\[^}]*\}").unwrap());
    MARKUP
        .find_iter(source)
        .map(|m| m.as_str())
        .eq(MARKUP.find_iter(translated).map(|m| m.as_str()))
}

/// Replace only the text of a validated batch and keep the last three
/// original/translated pairs for the next request, including split batches.
pub fn apply_translation(
    batch: &mut [Cue],
    translations: Vec<String>,
    previous: &mut Vec<(String, String)>,
) {
    let keep = 3usize.saturating_sub(batch.len());
    previous.drain(..previous.len().saturating_sub(keep));
    let skip = batch.len().saturating_sub(3);
    for (i, (cue, text)) in batch.iter_mut().zip(translations).enumerate() {
        let original = std::mem::replace(&mut cue.text, text);
        if i >= skip {
            previous.push((original, cue.text.clone()));
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/core/captions/translation.rs"]
mod tests;
