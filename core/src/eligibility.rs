//! Evaluate the same rules against a snapshot or a conditional write.
//! No storage, transport or query syntax is part of this interface.
use std::ops::{BitAnd, BitOr, Not};

pub trait Flag:
    Clone + From<bool> + BitAnd<Output = Self> + BitOr<Output = Self> + Not<Output = Self>
{
}
impl<T: Clone + From<bool> + BitAnd<Output = T> + BitOr<Output = T> + Not<Output = T>> Flag for T {}

pub const CHINESE: &[&str] = &["zh", "zho", "chi", "cmn", "yue", "chs", "cht"];
pub const AUTOMATIC_TRIGGERS: &[&str] = &["event", "reconcile", "cron"];

pub struct Evidence<T> {
    pub present: T,
    pub chinese: T,
    pub explicit: T,
    pub covered: T,
    pub embedded: T,
    pub sidecar: T,
    pub unknown_sidecar: T,
    pub unreviewed: T,
    pub hard: T,
    pub missing: T,
    pub automatic: T,
    pub review: T,
}

impl<T: Flag> Evidence<T> {
    pub fn needed(&self, resuming: T) -> T {
        let guided = self.automatic.clone() | self.review.clone();
        let uncovered = (self.explicit.clone() & !self.covered.clone())
            | (!self.explicit.clone()
                & !(self.chinese.clone() & (self.embedded.clone() | self.sidecar.clone())));
        let reviewable = self.unreviewed.clone()
            | (self.automatic.clone() & !self.chinese.clone() & self.hard.clone());
        let manual = self.missing.clone() & (resuming.clone() | !self.unknown_sidecar.clone());
        self.present.clone()
            & (resuming | uncovered)
            & ((guided.clone() & reviewable) | (!guided & manual))
    }
    pub fn timing(&self, source: T, private: T) -> T {
        source.clone()
            & self.automatic.clone()
            & !self.review.clone()
            & !private
            & self.covered.clone()
            & self.needed(true.into())
    }
    pub fn enqueue(&self, recheck: T, private: T) -> T {
        (self.automatic.clone() & self.covered.clone())
            | ((self.automatic.clone() | (!recheck.clone() & !private & self.chinese.clone()))
                & self.needed(false.into()))
    }
}

pub fn intake<T: Flag>(
    recheck: T,
    renamed: T,
    previous: T,
    upgrade: T,
    arrival: T,
    trigger: T,
) -> T {
    let prior = recheck | renamed;
    (prior.clone() & previous) | (!prior & (upgrade | (arrival & trigger)))
}
pub fn timing_candidate<T: Flag>(recheck: T, arrival: T, renamed: T, existing: T) -> T {
    !recheck & arrival & !renamed & !existing
}
pub fn enabled<T: Flag>(intake: T, private: T, restricted: T, public: T) -> T {
    intake & ((private.clone() & restricted) | (!private & public))
}

pub const PUBLIC_SOURCES: &[&str] = &["tmdb", "tvmaze", "wikidata", "bangumi", "imdb"];
pub const COLLECTED: &[&str] = &["已采集", "已采集，部分资料待翻译", "已采集，分集资料待补全"];

pub struct PublicIdentity<T> {
    pub public: T,
    pub identified: T,
    pub refreshed: T,
    pub healthy: T,
    pub collected: T,
    pub trusted_title: T,
    pub explicit_year: T,
    pub unspecified_year: T,
    pub dated: T,
    pub no_date: T,
    pub consistent: T,
}

impl<T: Flag> PublicIdentity<T> {
    pub fn eligible(self) -> T {
        self.public
            & self.identified
            & self.refreshed
            & self.healthy
            & self.collected
            & self.trusted_title
            & ((self.explicit_year & (self.no_date | self.consistent))
                | (self.unspecified_year & self.dated))
    }
}

pub fn trusted<T: Flag>(locked: T, verified: T, present: T) -> T {
    !locked & verified & present
}
pub fn completed<T: Flag>(covered: T, timing: T) -> T {
    covered & !timing
}
pub fn review<T: Flag>(covered: T, chinese: T) -> T {
    !covered & chinese
}

pub struct Existing<T> {
    pub automatic: T,
    pub inactive: T,
    pub same_version: T,
    pub completed: T,
    pub queued: T,
    pub failed: T,
    pub reserved: T,
    pub timing: T,
}

impl<T: Flag> Existing<T> {
    pub fn revisit(&self, recheck: T) -> T {
        !recheck | (self.automatic.clone() & self.same_version.clone() & !self.inactive.clone())
    }
    pub fn replace(self, recheck: T, automatic: T, changed_language: T, complete: T) -> T {
        let reopen =
            !complete.clone() & (self.completed | self.failed.clone() | self.timing.clone());
        let close = complete & (self.queued | self.failed) & !self.reserved & !self.timing;
        (!recheck.clone() & !self.same_version)
            | (self.automatic
                & automatic
                & !self.inactive
                & (changed_language | (recheck & (reopen | close))))
    }
}
pub const INACTIVE: &[&str] = &["paused", "cancelled", "running"];

pub fn restart<T: Flag>(automatic: T, language_changed: T, timing: T, lost: T) -> T {
    automatic & (language_changed | (timing & lost))
}
pub struct Stage<T> {
    pub task_changed: T,
    pub unavailable: T,
    pub stale: T,
    pub permissions_changed: T,
    pub disabled: T,
    pub language_changed: T,
    pub identity_changed: T,
    pub timing: T,
    pub eligible_timing: T,
    pub needed: T,
    pub automatic: T,
    pub review: T,
    pub covered: T,
}
impl<T: Flag> Stage<T> {
    /// Priority is significant. A stale lease must never trigger a new search.
    pub fn transitions(self) -> [(T, &'static str); 10] {
        let automatic = self.automatic;
        let invalid = self.language_changed.clone() | !self.needed.clone();
        [
            (self.task_changed | self.unavailable, "queued"),
            (self.stale, "cancelled"),
            (
                self.permissions_changed | (automatic.clone() & self.disabled),
                "paused",
            ),
            (
                (automatic.clone() & self.language_changed) | self.identity_changed,
                "queued",
            ),
            (self.timing.clone() & self.eligible_timing, "running"),
            (self.timing.clone() & self.needed, "queued"),
            (self.timing, "cancelled"),
            (automatic.clone() & self.covered, "done"),
            (invalid.clone() & (automatic | self.review), "cancelled"),
            (invalid, "failed"),
        ]
    }
}

pub fn reset_source<T: Flag>(timing: T, changed: T, automatic: T, review: T, lost: T) -> T {
    timing & (changed | !automatic | review | lost)
}

/// Bounded transport retries precede the slower search for alternative tracks.
pub const BUSY_RETRIES: usize = 2;
pub const REVISIT_SECONDS: &[u32] = &[900, 1800, 3600, 7200, 14400, 21600];

pub fn valid_duration(seconds: f64) -> bool {
    seconds > 0. && seconds <= 6. * 3600.
}

pub struct Claim {
    pub automatic: bool,
    pub review: bool,
    pub covered: bool,
}
impl Claim {
    pub fn stop(
        &self,
        available: bool,
        enabled: impl FnOnce() -> bool,
    ) -> Option<(&'static str, &'static str)> {
        if !available {
            return Some(if self.automatic && self.covered {
                ("done", "已有目标字幕")
            } else if !self.automatic && !self.review {
                ("failed", "影片、目标语言或外挂已变化，不会覆盖已有文件")
            } else {
                ("cancelled", "影片或字幕状态已变化，取消字幕任务")
            });
        }
        (self.automatic && !enabled())
            .then_some(("paused", "自动字幕补齐未启用，请检查设置与媒体库挂载"))
    }
    pub fn skip_review(&self, chinese: bool) -> bool {
        self.automatic && self.review && !chinese
    }
    pub fn follow_up<'a>(&self, state: &str, hard: bool, detail: &'a str) -> Option<&'a str> {
        if self.review && self.automatic && !hard {
            match state {
                "failed" => Some("画面核查未完成，继续查找字幕"),
                "done" => Some(detail),
                _ => None,
            }
        } else {
            None
        }
    }
}

pub const REVIEW_VERSION: i32 = 2;
pub const REVIEWED: &[&str] = &["done", "failed"];
pub const RESTRICTED: &[&str] = &["av"];
pub fn private<T: Flag>(library: T, item: T) -> T {
    library | item
}
pub fn review_again<T: Flag>(review: T, finished: T, outdated: T, same: T) -> T {
    review & finished & outdated & same
}
pub fn backfill<T: Flag>(absent: T, again: T, private: T, chinese: T) -> T {
    (absent | again) & !private & chinese
}
pub fn caption_state<T: Flag>(
    local: T,
    sidecar: T,
    embedded: T,
    hard: T,
    missing: T,
    no_sidecar: T,
) -> [(T, &'static str); 4] {
    [
        (local, ""),
        (sidecar | embedded, "track"),
        (hard, "hard"),
        (missing & no_sidecar, "missing"),
    ]
}
pub const NO_CAPTIONS: &[&str] = &["music", "novel", "comic"];
pub const HARD: &[&str] = &["hard", "autoHard"];
pub const UNKNOWN: &str = "unknown";

pub fn manual_review(action: &str) -> &'static str {
    match action {
        "captionHard" => "hard",
        "captionMissing" => "missing",
        "captionReset" => "reset",
        _ => "",
    }
}
pub fn editable<T: Flag>(local: T, reset: T, embedded: T, sidecar: T, missing: T, absent: T) -> T {
    !local & (reset | (!embedded & !sidecar & (!missing | absent)))
}
pub const AVAILABLE: &[&str] = &["hard", "track"];
pub const MISSING: &str = "missing";

pub const COVERED: &str = "已有目标字幕";
pub const RECHECK: &str = "字幕或媒体库语言已变化，等待重新核对";
pub const VERIFY: &str = "核对版本";
pub const PUBLISH: &str = "写入独立外挂";
pub const BUSY: &str = "翻译服务暂不可用，等待自动重试";
pub const STAGE_DETAILS: &[(&str, &str)] = &[
    ("queued", "媒体库或任务已变化，等待重新核对"),
    ("done", COVERED),
    ("paused", "自动字幕设置或媒体库权限已变化，请检查后继续"),
    ("failed", "影片、目标语言或外挂已变化，不会覆盖已有文件"),
];
pub const CANCEL_DETAIL: &str = "影片或字幕状态已变化，取消字幕任务";
pub fn retry_fill<T: Flag>(automatic: T, review: T) -> T {
    automatic & !review
}
pub fn busy_retry<T: Flag>(unconfigured: T, remaining: T, fill: T) -> T {
    unconfigured & remaining & fill
}
pub fn controllable<T: Flag>(running: T, publishing: T) -> T {
    !(running & publishing)
}

#[cfg(test)]
#[path = "../../tests/core/eligibility.rs"]
pub(crate) mod tests;
