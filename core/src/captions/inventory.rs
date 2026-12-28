use super::{chinese, folder, managed_tag, partial};
use crate::language;
use serde::Serialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SidecarKind {
    SubRip,
    TextOrPgs,
    Other,
}

pub struct Pending {
    pub path: PathBuf,
    pub labelled: bool,
    pub unique_video: bool,
}

// Chinese statistics and library-language availability answer different questions.
#[derive(Default, Serialize)]
pub struct Inventory {
    pub sidecar: Option<&'static str>,
    pub target: bool,
    #[serde(skip)]
    pub obsolete: Vec<PathBuf>,
    #[serde(skip)]
    pub pending: Vec<Pending>,
    #[serde(skip)]
    pub check_timing_copy: bool,
}

impl Inventory {
    fn observe(
        &mut self,
        label: &str,
        status: &'static str,
        locale: &str,
        check: Option<(&Path, bool)>,
    ) {
        if self.sidecar.is_none() || status == "yes" || self.sidecar == Some("no") {
            self.sidecar = Some(status);
        }
        if self.target || partial(label) {
            return;
        }
        let labelled = language::matches(label, locale);
        if let Some((path, unique_video)) = check {
            if labelled || label.eq_ignore_ascii_case("srt") {
                self.pending.push(Pending {
                    path: path.to_owned(),
                    labelled,
                    unique_video,
                });
            }
        } else if labelled {
            self.target = true;
        }
    }
}

// Index stems once. A subtitle is assigned only to the longest matching video stem.
pub fn index<'a>(
    files: impl IntoIterator<Item = &'a str>,
    captions: Vec<PathBuf>,
    imports: &mut Vec<(String, PathBuf, String)>,
    locale: &str,
    check_srt: bool,
    classify: fn(&Path) -> SidecarKind,
) -> HashMap<String, Inventory> {
    let mut stems: HashMap<_, Vec<_>> = HashMap::new();
    for f in files {
        stems
            .entry(Path::new(f).with_extension(""))
            .or_default()
            .push(f);
    }
    let mut result = HashMap::<String, Inventory>::new();
    for path in captions {
        let Some(dir) = path.parent() else { continue };
        let Some(name) = path.file_name().and_then(|v| v.to_str()) else {
            continue;
        };
        let base = if folder(dir) {
            dir.parent().unwrap_or(dir)
        } else {
            dir
        };
        for (i, _) in name.rmatch_indices('.') {
            let Some(videos) = stems.get(&base.join(&name[..i])) else {
                continue;
            };
            let kind = classify(&path);
            let language = chinese(&name[i + 1..]);
            if videos.len() == 1
                && (language != "unknown" || !name[i + 1..].contains('.'))
                && !partial(&name[i + 1..])
                && kind != SidecarKind::Other
            {
                imports.push((videos[0].to_owned(), path.clone(), name[i + 1..].to_owned()));
            }
            for video in videos {
                result.entry((*video).to_owned()).or_default().observe(
                    &name[i + 1..],
                    language,
                    locale,
                    (check_srt
                        && kind == SidecarKind::SubRip
                        && (videos.len() == 1 || name[i + 1..].contains('.')))
                    .then_some((path.as_path(), videos.len() == 1)),
                );
            }
            break;
        }
    }
    result
}

#[derive(Default)]
pub struct ManagedTracks {
    imported: bool,
    generated: bool,
}

impl ManagedTracks {
    pub fn observe(&mut self, previous: &mut Inventory, file: PathBuf, text: bool, locale: &str) {
        let Some(name) = file.file_name().and_then(|n| n.to_str()) else {
            return;
        };
        let target = language::tag(locale);
        let managed = text.then(|| managed_tag(name)).flatten();
        let stale = !target.is_empty() && managed.is_some_and(|tag| language::tag(tag) != target);
        if managed.is_some() && !stale && name.ends_with(".srt") {
            self.imported |= name.starts_with("import-");
            self.generated |= name.starts_with("mymedia.");
            previous.check_timing_copy = self.imported && self.generated;
        }
        previous.observe(name, chinese(name), if stale { "" } else { locale }, None);
        if stale {
            previous.obsolete.push(file);
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/core/captions/inventory.rs"]
mod tests;
