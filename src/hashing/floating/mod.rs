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
use std::sync::OnceLock;
use std::time::Duration;

/// Where Node's release index is: `CIGEN_NODE_DIST_URL` (a `file://` directory in tests), else
/// `https://nodejs.org/dist`. The index is `index.json` there.
const NODE_DIST_URL_VAR: &str = "CIGEN_NODE_DIST_URL";
const NODE_DIST_URL: &str = "https://nodejs.org/dist";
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

impl FloatingPin {
    pub fn rust(channel: String) -> Self {
        Self {
            toolchain: "rust".to_string(),
            channel,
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

    fn node_index(&self) -> std::result::Result<&NodeIndex, &str> {
        self.node_index
            .get_or_init(|| fetch_node_index().map_err(|error| format!("{error:#}")))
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
    if let Source::AsOf { channels, .. } | Source::Fixed { channels } = &source {
        channels.meet(pin);
    }
    let FloatingPin { toolchain, channel } = pin;
    if toolchain == "node" {
        return resolve_node(channel, &source);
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

fn fixed(name: &str) -> Resolution {
    Resolution {
        value: "not resolved".to_string(),
        described: format!("{name}, by name only (not resolved)"),
    }
}

/// A loose Node version: the newest release it takes in, from the index fetched once per
/// process, or as of the replayed commit's date.
fn resolve_node(spec: &str, source: &Source) -> Resolution {
    let name = format!("Node `{spec}`");
    let parsed = match node::parse_spec(spec) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => {
            return Resolution {
                value: spec.to_string(),
                described: format!("{name}, an exact release"),
            };
        }
        Err(error) => return unresolved(&name, &format!("{error:#}")),
    };
    let (index, date) = match source {
        Source::Live => match live_node_index() {
            Ok(index) => (index, None),
            Err(error) => {
                let resolution = unresolved(&name, error);
                eprintln!("warning: {}", resolution.described);
                return resolution;
            }
        },
        Source::AsOf { date, channels } => match channels.node_index() {
            Ok(index) => (index, Some(date.as_str())),
            Err(error) => return unresolved(&name, error),
        },
        Source::Fixed { .. } => return fixed(&name),
    };
    let when = date.map_or(String::new(), |date| format!(" as of {date}"));
    match index.newest(&parsed, date) {
        Some(release) => Resolution {
            value: release.tag.clone(),
            described: format!(
                "{name}{when} ({}, the newest release it takes in)",
                release.tag
            ),
        },
        None => Resolution {
            value: "no release".to_string(),
            described: format!("{name}, which no Node release{when} satisfies"),
        },
    }
}

/// Node's release index, fetched once per process.
fn live_node_index() -> std::result::Result<&'static NodeIndex, &'static str> {
    static INDEX: OnceLock<std::result::Result<NodeIndex, String>> = OnceLock::new();
    INDEX
        .get_or_init(|| fetch_node_index().map_err(|error| format!("{error:#}")))
        .as_ref()
        .map_err(String::as_str)
}

fn fetch_node_index() -> Result<NodeIndex> {
    let text = fetch(
        NODE_DIST_URL_VAR,
        NODE_DIST_URL,
        "index.json",
        INDEX_TIMEOUT,
    )?;
    NodeIndex::parse(&text)
}

/// A value no other run hashes, so no pass matches it and the job runs.
pub(super) fn unresolved(name: &str, error: &str) -> Resolution {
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
fn fetch(base_var: &str, default: &str, path: &str, timeout: Duration) -> Result<String> {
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
