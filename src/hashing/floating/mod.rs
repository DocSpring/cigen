//! Floating toolchains: a pin that names a moving target (Rust's `toolchain: stable`, `nightly`,
//! `1.80`; Node's `22`, `lts/*`, an `engines.node` range). Hashing the name would keep a job's
//! hash when a new release ships, so a job that only fails with the new release would keep
//! skipping. Instead the hash covers what the name resolves to: for Rust, the channel's current
//! manifest from the Rust dist server; for Node, the newest release it takes in from Node's
//! release index.
//!
//! - A failed fetch never skips: the hash gets a value used once, so no pass matches it.
//! - Each channel, and Node's index, is fetched once per process, so hashing many jobs costs
//!   one request each.
//! - Replay resolves a pin as of each commit's date instead (`Source::AsOf`), or not at all
//!   with `--no-resolve` (`Source::Fixed`).

mod channel;
mod index;
mod node;
mod rust;

pub use channel::{floating as floating_rust_channel, from_file as rust_channel_from_file};
pub use index::{ManifestIndex, utc_date};
pub use node::{NodeIndex, NodeSpec, parse_spec as node_spec};

use anyhow::{Context, Result};
use serde::Serialize;
use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

pub(super) const TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const INDEX_TIMEOUT: Duration = Duration::from_secs(30);

/// A pin whose toolchain cigen resolves when hashing.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct FloatingPin {
    /// The toolchain family (`rust`, `node`).
    pub toolchain: String,
    /// What to resolve: a Rust channel (`stable`, `1.80`) or a loose Node version (`22`,
    /// `lts/*`, `>=20 <23`).
    pub channel: String,
}

/// The `toolchain` of a pin that stands for something the job depends on that cigen can't hash.
const UNHASHABLE: &str = "unhashable";

impl FloatingPin {
    pub fn rust(channel: String) -> Self {
        Self {
            toolchain: "rust".to_string(),
            channel,
        }
    }

    /// Something the job depends on that cigen can't hash (an untracked file a manifest names,
    /// a reference it can't read), said in `reason`. It resolves to a value used once, so the
    /// job runs every time, with a warning, in CI and in replay alike.
    pub fn unhashable(reason: String) -> Self {
        Self {
            toolchain: UNHASHABLE.to_string(),
            channel: reason,
        }
    }

    /// A loose Node version, already checked with `node_spec`.
    pub fn node(spec: String) -> Self {
        Self {
            toolchain: "node".to_string(),
            channel: spec,
        }
    }
}

/// What a floating pin resolved to, as hashed, and how `cigen explain` describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolution {
    pub value: String,
    pub described: String,
}

/// What one replay knows about floating pins: Rust's manifest index and Node's release index,
/// each fetched the first time a commit needs it, and every pin it met.
#[derive(Default)]
pub struct ReplayChannels {
    index: OnceCell<std::result::Result<ManifestIndex, String>>,
    node_index: OnceCell<std::result::Result<NodeIndex, String>>,
    seen: RefCell<BTreeSet<String>>,
}

impl ReplayChannels {
    /// Why fetching a release list failed, if one was needed and did: which list, and the
    /// error.
    pub fn error(&self) -> Option<String> {
        let failed =
            |list: &str, error: Option<&String>| error.map(|error| format!("{list} ({error})"));
        failed(
            "Rust's release list",
            self.index.get().and_then(|index| index.as_ref().err()),
        )
        .or_else(|| {
            failed(
                "Node's release index",
                self.node_index.get().and_then(|index| index.as_ref().err()),
            )
        })
    }

    /// The channels met, as `<toolchain> <channel>`.
    pub fn seen(&self) -> Vec<String> {
        self.seen.borrow().iter().cloned().collect()
    }

    fn index(&self) -> std::result::Result<&ManifestIndex, &str> {
        self.index
            .get_or_init(|| rust::fetch_index().map_err(|error| format!("{error:#}")))
            .as_ref()
            .map_err(String::as_str)
    }

    pub(super) fn node_index(&self) -> std::result::Result<&NodeIndex, &str> {
        self.node_index
            .get_or_init(|| node::fetch_index(INDEX_TIMEOUT).map_err(|error| format!("{error:#}")))
            .as_ref()
            .map_err(String::as_str)
    }

    fn meet(&self, pin: &FloatingPin) {
        self.seen
            .borrow_mut()
            .insert(format!("{} {}", pin.toolchain, pin.channel));
    }
}

/// How floating pins are resolved on this thread.
#[derive(Clone, Default)]
pub enum Source {
    /// The channel's current manifest (CI, `cigen hash`, `cigen explain`).
    #[default]
    Live,
    /// The channel's latest manifest on or before `date` (`YYYY-MM-DD`), for replay.
    AsOf {
        date: String,
        channels: Rc<ReplayChannels>,
    },
    /// Not resolved: the channel's name alone (replay's `--no-resolve`).
    Fixed { channels: Rc<ReplayChannels> },
}

thread_local! {
    static SOURCE: RefCell<Source> = const { RefCell::new(Source::Live) };
}

/// Runs `f` with floating pins resolved from `source`.
pub fn with_source<T>(source: Source, f: impl FnOnce() -> T) -> T {
    let previous = SOURCE.with(|current| current.replace(source));
    let result = f();
    SOURCE.with(|current| current.replace(previous));
    result
}

/// What `pin` resolves to now, from the thread's source.
pub fn resolve(pin: &FloatingPin) -> Resolution {
    let source = SOURCE.with(|current| current.borrow().clone());
    if pin.toolchain == UNHASHABLE {
        let resolution = Resolution {
            described: format!("{}; this hash is used once and the job runs", pin.channel),
            ..unresolved(&pin.channel, "")
        };
        if matches!(source, Source::Live) {
            eprintln!("warning: {}", resolution.described);
        }
        return resolution;
    }
    if let Source::AsOf { channels, .. } | Source::Fixed { channels } = &source {
        channels.meet(pin);
    }
    let FloatingPin { toolchain, channel } = pin;
    if toolchain == "node" {
        return node::resolve(channel, &source);
    }
    match source {
        Source::Live => rust::live(channel),
        Source::AsOf { date, channels } => match channels.index() {
            Ok(index) => rust::as_of(channel, &date, index),
            Err(error) => unresolved(&rust::name(channel), error),
        },
        Source::Fixed { .. } => fixed(&rust::name(channel)),
    }
}

pub(super) fn fixed(name: &str) -> Resolution {
    Resolution {
        value: "not resolved".to_string(),
        described: format!("{name}, by name only (not resolved)"),
    }
}

thread_local! {
    static USED_ONCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether anything hashed on this thread so far, a needed job's pins included, got a value
/// used once: a hash that holds one matches no other, the planner's included.
pub fn hashed_a_value_used_once() -> bool {
    USED_ONCE.with(std::cell::Cell::get)
}

/// A value no other run hashes, so no pass matches it and the job runs.
pub(super) fn unresolved(name: &str, error: &str) -> Resolution {
    USED_ONCE.with(|used| used.set(true));
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    Resolution {
        value: format!("unresolved {} {nanos}", std::process::id()),
        described: format!(
            "{name}, which couldn't be resolved ({error}), so this hash is used once and the job \
             runs"
        ),
    }
}

/// The text at `path` under the base URL in `base_var`, else `default`.
pub(super) fn fetch(
    base_var: &str,
    default: &str,
    path: &str,
    timeout: Duration,
) -> Result<String> {
    let base = std::env::var(base_var).unwrap_or_else(|_| default.to_string());
    let url = format!("{}/{path}", base.trim_end_matches('/'));
    if let Some(local) = url.strip_prefix("file://") {
        return std::fs::read_to_string(local).with_context(|| format!("reading {url}"));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .build()
        .into();
    let mut response = agent
        .get(&url)
        .call()
        .with_context(|| format!("fetching {url}"))?;
    response
        .body_mut()
        .read_to_string()
        .with_context(|| format!("reading {url}"))
}

#[cfg(test)]
mod tests;
