//! Public SPlayer lookup. Only send the four content digests, a fixed dummy
//! filename and a language. Candidate tickets and media paths stay private.
use super::{Job, Storage};
use crate::language;
use crate::providers::Sources;
use crate::providers::UNAVAILABLE;
use crate::shooter::{BAD, Ticket, decode, dialogue, languages, plain};
use crate::{Cue, Work, timing::within};
use md5::{Digest, Md5};
use std::{
    collections::VecDeque,
    io::SeekFrom,
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

#[cfg(test)]
#[path = "../../../tests/core/discovery/shooter/tests.rs"]
mod tests;

const BLOCK: u64 = 4096;
const REQUEST: Duration = Duration::from_secs(10);

pub struct Candidate {
    pub label: &'static str,
    pub matched: bool,
}

pub struct Search {
    http: Sources,
    hash: String,
    version: String,
    target: &'static str,
    languages: VecDeque<&'static str>,
    label: &'static str,
    tickets: VecDeque<Ticket>,
    remaining: Duration,
    downloads: usize,
}

fn available(t: &impl Job) -> bool {
    !t.review() && !t.private_media() && t.valid() && (!t.auto_fill() || t.auto_enabled())
}

// SPlayer's original sphash.cc divides before doubling the second offset.
// This is a media lookup protocol, never an integrity or authorization check.
async fn fingerprint(
    path: &Path,
    version: &str,
    stamp: fn(&std::fs::Metadata) -> String,
) -> Work<Option<String>> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .await
        .map_err(|_| UNAVAILABLE)?;
    let meta = file.metadata().await.map_err(|_| UNAVAILABLE)?;
    let size = meta.len();
    if !meta.is_file() || size < BLOCK * 2 || stamp(&meta) != version {
        return Ok(None);
    }
    let mut block = vec![0; BLOCK as usize];
    let mut parts = Vec::with_capacity(4);
    for pos in [BLOCK, size / 3 * 2, size / 3, size - BLOCK * 2] {
        let seek = file.seek(SeekFrom::Start(pos)).await;
        seek.map_err(|_| UNAVAILABLE)?;
        // The second read may reach EOF for a short clip (8–12 KiB).
        let bytes = &mut block[..BLOCK.min(size - pos) as usize];
        file.read_exact(bytes).await.map_err(|_| UNAVAILABLE)?;
        let digest = u128::from_be_bytes(Md5::digest(bytes).into());
        parts.push(format!("{digest:032x}"));
    }
    let after = file.metadata().await.map_err(|_| UNAVAILABLE)?;
    Ok((stamp(&after) == version).then(|| parts.join(";")))
}

// Force ASS input and allow only pipes. Feed and drain concurrently so neither
// stream can deadlock when the provider response exceeds a kernel pipe buffer.
async fn styled(text: &str) -> Work<Vec<Cue>> {
    let mut command = Command::new("ffmpeg");
    command.args([
        "-nostdin",
        "-v",
        "error",
        "-threads",
        "1",
        "-protocol_whitelist",
        "pipe",
        "-f",
        "ass",
        "-i",
        "pipe:0",
        "-map",
        "0:s:0",
        "-f",
        "srt",
        "pipe:1",
    ]);
    convert(command, text, 4 * 1024 * 1024).await
}

async fn convert(mut command: Command, text: &str, limit: u64) -> Work<Vec<Cue>> {
    let mut child = command
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| UNAVAILABLE)?;
    let mut input = child.stdin.take().ok_or(UNAVAILABLE)?;
    let mut output = child.stdout.take().ok_or(UNAVAILABLE)?.take(limit + 1);
    let mut bytes = Vec::new();
    let send = async move {
        input.write_all(text.as_bytes()).await?;
        input.shutdown().await
    };
    let read = async {
        let count = output.read_to_end(&mut bytes).await?;
        if count > limit as usize {
            return Err(std::io::Error::other(BAD));
        }
        Ok(())
    };
    tokio::try_join!(send, read).map_err(|_| BAD)?;
    if !child.wait().await.is_ok_and(|s| s.success()) {
        return Err(BAD);
    }
    crate::parse(&bytes)
}

async fn parse(
    bytes: &[u8],
    styled: bool,
    delay: i32,
    duration: f64,
    label: &str,
) -> Work<Vec<Cue>> {
    let text = decode(bytes)?;
    let mut cues = if styled {
        self::styled(&text).await?
    } else {
        plain(&text)?
    };
    let offset = i64::from(delay);
    if !within(&cues, duration, offset) || !dialogue(&cues, label) {
        return Err(BAD);
    }
    for cue in &mut cues {
        cue.start += offset;
        cue.end += offset;
    }
    Ok(cues)
}

pub async fn hash<T: Job>(t: &T) -> Work<Option<String>> {
    if !available(t) {
        return Ok(None);
    }
    let Some((version, _)) = t.version().rsplit_once(':') else {
        return Ok(None);
    };
    let digest = fingerprint(Path::new(t.path()), version, T::Storage::version);
    timeout(REQUEST, digest).await.map_err(|_| UNAVAILABLE)?
}

pub(crate) fn valid_hash(hash: &str) -> bool {
    hash.len() == 131
        && hash.split(';').count() == 4
        && hash
            .split(';')
            .all(|v| v.len() == 32 && v.bytes().all(|c| c.is_ascii_hexdigit()))
}

impl Search {
    pub async fn new<T: Job>(t: &T, allow_foreign: bool) -> Work<Option<Self>> {
        if languages(t.language(), allow_foreign).is_empty() {
            return Ok(None);
        }
        let Some(hash) = hash(t).await? else {
            return Ok(None);
        };
        let mut search = Self::from_hash(hash, t.language(), allow_foreign)?;
        search.http = search.http.with_pacing(T::Storage::pacing());
        search.version = t.version().to_owned();
        Ok(Some(search))
    }
    pub fn from_hash(hash: String, language: &str, allow_foreign: bool) -> Work<Self> {
        if !valid_hash(&hash) {
            return Err(BAD);
        }
        Ok(Self {
            http: Sources::new()?,
            hash,
            version: String::new(),
            target: language::tag(language),
            languages: languages(language, allow_foreign),
            label: "",
            tickets: VecDeque::new(),
            remaining: Duration::from_secs(30),
            downloads: 4,
        })
    }

    pub async fn next_for(&mut self, t: &impl Job) -> Option<Work<(Candidate, Vec<Cue>)>> {
        let current = self.current(t);
        self.next(t.duration(), &|| current && available(t)).await
    }

    fn current(&self, t: &impl Job) -> bool {
        self.version == t.version() && self.target == language::tag(t.language()) && available(t)
    }

    async fn fetch(
        &mut self,
        duration: f64,
        valid: &(dyn Fn() -> bool + Sync),
    ) -> Work<Option<(Candidate, Vec<Cue>)>> {
        while self.tickets.is_empty() {
            let Some(label) = self.languages.pop_front() else {
                return Ok(None);
            };
            let Some(tickets) = self.http.shooter_lookup(&self.hash, label, valid).await? else {
                return Ok(None);
            };
            self.label = label;
            self.tickets = tickets;
        }
        let ticket = self.tickets.pop_front().ok_or(BAD)?;
        self.downloads -= 1;
        let Some(bytes) = self.http.shooter_download(&ticket, valid).await? else {
            return Ok(None);
        };
        let cues = parse(&bytes, ticket.styled, ticket.delay, duration, self.label).await?;
        if !valid() {
            return Ok(None);
        }
        Ok(Some((
            Candidate {
                label: self.label,
                matched: language::matches(self.label, self.target),
            },
            cues,
        )))
    }

    pub async fn next(
        &mut self,
        duration: f64,
        valid: &(dyn Fn() -> bool + Sync),
    ) -> Option<Work<(Candidate, Vec<Cue>)>> {
        if !valid() || self.remaining.is_zero() || self.downloads == 0 {
            self.remaining = Duration::ZERO;
            return None;
        }
        let start = Instant::now();
        let result = timeout(self.remaining, self.fetch(duration, valid))
            .await
            .unwrap_or(Err(UNAVAILABLE));
        self.remaining = if matches!(result, Ok(None) | Err(UNAVAILABLE)) {
            Duration::ZERO
        } else {
            self.remaining.saturating_sub(start.elapsed())
        };
        result.transpose()
    }
}
