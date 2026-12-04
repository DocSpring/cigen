//! Floating toolchains: a pin that names a moving target (`toolchain: stable`, `nightly`,
//! `1.80`). Hashing the name would keep a job's hash when a new release ships, so a job that
//! only fails with the new compiler would keep skipping. Instead the hash covers what the name
//! resolves to: the channel's current manifest, fetched from the Rust dist server.
//!
//! - A failed fetch never skips: the hash gets a value used once, so no pass matches it.
//! - Each channel is fetched once per process, so hashing many jobs costs one request.
//! - Replay resolves a channel as of each commit's date instead (`Source::AsOf`), or not at all
//!   with `--no-resolve` (`Source::Fixed`).

mod channel;
mod index;

pub use channel::{floating as floating_rust_channel, from_file as rust_channel_from_file};
pub use index::{ManifestIndex, utc_date};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Where the dist server is: `CIGEN_RUST_DIST_URL` (a `file://` directory in tests), else
/// `https://static.rust-lang.org`. Channel checksums are under `dist/`.
const DIST_URL_VAR: &str = "CIGEN_RUST_DIST_URL";
const DIST_URL: &str = "https://static.rust-lang.org";
const TIMEOUT: Duration = Duration::from_secs(5);
const INDEX_TIMEOUT: Duration = Duration::from_secs(30);

/// A pin whose toolchain cigen resolves when hashing.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct FloatingPin {
    /// The toolchain family (`rust`).
    pub toolchain: String,
    /// The channel to resolve (`stable`, `nightly`, `1.80`).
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
}

/// What a floating pin resolved to, as hashed, and how `cigen explain` describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolution {
    pub value: String,
    pub described: String,
}

/// What one replay knows about floating channels: the manifest index, fetched the first time a
/// commit needs it, and every channel it met.
#[derive(Default)]
pub struct ReplayChannels {
    index: OnceCell<std::result::Result<ManifestIndex, String>>,
    seen: RefCell<BTreeSet<String>>,
}

impl ReplayChannels {
    /// Why fetching the index failed, if it was needed and did.
    pub fn error(&self) -> Option<&str> {
        self.index.get()?.as_ref().err().map(String::as_str)
    }

    /// The channels met, as `<toolchain> <channel>`.
    pub fn seen(&self) -> Vec<String> {
        self.seen.borrow().iter().cloned().collect()
    }

    fn index(&self) -> std::result::Result<&ManifestIndex, &str> {
        self.index
            .get_or_init(|| fetch_index().map_err(|error| format!("{error:#}")))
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
        let resolution = unresolved(&pin.channel, "cigen can't hash it");
        if matches!(source, Source::Live) {
            eprintln!("warning: {}", resolution.described);
        }
        return resolution;
    }
    if let Source::AsOf { channels, .. } | Source::Fixed { channels } = &source {
        channels.meet(pin);
    }
    let FloatingPin { toolchain, channel } = pin;
    let name = format!("the {toolchain} `{channel}` channel");
    match source {
        Source::Live => live(channel, &name),
        Source::AsOf { date, channels } => match channels.index() {
            Ok(index) => match index.as_of(channel, &date) {
                Some(published) => Resolution {
                    value: format!("manifest of {published}"),
                    described: format!("{name} as of {date} (its manifest of {published})"),
                },
                None => Resolution {
                    value: "no manifest".to_string(),
                    described: format!("{name}, which had no release by {date}"),
                },
            },
            Err(error) => unresolved(&name, error),
        },
        Source::Fixed { .. } => Resolution {
            value: "not resolved".to_string(),
            described: format!("{name}, by name only (not resolved)"),
        },
    }
}

/// The channel's current checksum, fetched once per process.
fn live(channel: &str, name: &str) -> Resolution {
    static CACHE: OnceLock<Mutex<BTreeMap<String, Resolution>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut cache = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cache
        .entry(channel.to_string())
        .or_insert_with(|| match fetch_checksum(channel) {
            Ok(checksum) => Resolution {
                described: format!("{name}'s current manifest (sha256 {})", &checksum[..12]),
                value: checksum,
            },
            Err(error) => {
                let resolution = unresolved(name, &format!("{error:#}"));
                eprintln!("warning: {}", resolution.described);
                resolution
            }
        })
        .clone()
}

/// A value no other run hashes, so no pass matches it and the job runs.
fn unresolved(name: &str, error: &str) -> Resolution {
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

fn fetch_checksum(channel: &str) -> Result<String> {
    let body = fetch(&format!("dist/channel-rust-{channel}.toml.sha256"), TIMEOUT)?;
    let checksum = body.split_whitespace().next().unwrap_or_default();
    if checksum.len() != 64 || !checksum.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("the checksum file for channel `{channel}` doesn't hold a sha256");
    }
    Ok(checksum.to_ascii_lowercase())
}

fn fetch_index() -> Result<ManifestIndex> {
    let text = fetch("manifests.txt", INDEX_TIMEOUT)?;
    Ok(ManifestIndex::parse(&text))
}

/// The text at `path` on the dist server.
fn fetch(path: &str, timeout: Duration) -> Result<String> {
    let base = std::env::var(DIST_URL_VAR).unwrap_or_else(|_| DIST_URL.to_string());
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
