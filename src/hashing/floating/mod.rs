//! Floating toolchains: a pin that names a moving target (Rust's `toolchain: stable`, `nightly`,
//! `1.80`; Node's `22`, `lts/*`, an `engines.node` range; an image tag; an action's tag or branch). Hashing the name would keep a job's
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

mod action;
mod channel;
mod context;
mod fetch;
mod image;
mod index;
mod node;
mod planned;
mod replay;
mod rust;

pub use action::{
    commit_now as action_commit_now, is_commit as is_action_commit, key as action_key,
    moved_since_plan, resolved_an_action_ref_itself, take_resolved_action_refs,
    with_planned_action_refs,
};
pub use channel::from_file as rust_channel_from_file;
pub use channel::from_text as rust_channel_from_text;
pub use context::{ImageContext, image_context, with_image_context};
pub(super) use fetch::fetch;
pub use image::{ImageRef, docker_hub_last_pushed};
pub use index::{ManifestIndex, utc_date};
pub use node::{NodeIndex, NodeSpec, parse_spec as node_spec};
pub use planned::{
    is_checksum, resolved_a_rust_channel_itself, take_resolved_rust_channels,
    with_planned_rust_channels,
};
pub use replay::ReplayChannels;

use serde::Serialize;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

pub(super) const TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const INDEX_TIMEOUT: Duration = Duration::from_secs(30);

/// A pin whose toolchain cigen resolves when hashing.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct FloatingPin {
    /// The toolchain family (`rust`, `node`).
    pub toolchain: String,
    /// What to resolve: a Rust channel (`stable`, `1.80`) or a Node version (`22`, `lts/*`,
    /// `>=20 <23`, or an exact `22.11.0`, which resolves to itself).
    pub channel: String,
    /// The hash step's output that gets the release it resolved to, which the job installs
    /// (Node's: `node_release_<digest of the module's path>`). Not hashed.
    #[serde(skip)]
    pub output: Option<String>,
    /// The host a Rust toolchain names (`stable-aarch64-apple-darwin`), whose toolchain rustup
    /// installs, for `cigen check-toolchains`. Not hashed: the name it's in already is.
    #[serde(skip)]
    pub host: Option<String>,
}

/// The `toolchain` of a pin that stands for something the job depends on that cigen can't hash.
const UNHASHABLE: &str = "unhashable";
/// The `toolchain` of a container image's pin.
pub const IMAGE: &str = "image";
/// The `toolchain` of an action's pin: one from another repository, by tag or branch.
pub const ACTION: &str = "action";

impl FloatingPin {
    /// The floating Rust toolchain `spec` (`stable`, `1.80-aarch64-apple-darwin`), if it floats.
    pub fn rust(spec: &str) -> Option<Self> {
        let channel = channel::floating(spec)?;
        Some(Self {
            toolchain: "rust".to_string(),
            host: channel::host(spec),
            channel,
            output: None,
        })
    }

    /// The name rustup knows the toolchain by: the channel, with its host when it names one.
    pub fn rust_toolchain(&self) -> String {
        match &self.host {
            Some(host) => format!("{}-{host}", self.channel),
            None => self.channel.clone(),
        }
    }

    /// Something the job depends on that cigen can't hash (an untracked file a manifest names,
    /// a reference it can't read), said in `reason`. It resolves to a value used once, so the
    /// job runs every time, with a warning, in CI and in replay alike.
    pub fn unhashable(reason: String) -> Self {
        Self {
            toolchain: UNHASHABLE.to_string(),
            channel: reason,
            output: None,
            host: None,
        }
    }

    /// A container image the job runs in or beside (`rust:latest`), resolved to the digest its
    /// tag points to. A digest-pinned reference resolves to itself.
    pub fn image(reference: String) -> Self {
        Self {
            toolchain: IMAGE.to_string(),
            channel: reference,
            output: None,
            host: None,
        }
    }

    /// An action from another repository by tag or branch, as `owner/repo@ref` (`action_key`),
    /// resolved to the commit the ref points to.
    pub fn action(key: String) -> Self {
        Self {
            toolchain: ACTION.to_string(),
            channel: key,
            output: None,
            host: None,
        }
    }

    /// The Node version of the `node` module in `path`, already checked with `node_spec`.
    pub fn node(spec: String, path: &str) -> Self {
        Self {
            toolchain: "node".to_string(),
            channel: spec,
            output: Some(node_release_output(path)),
            host: None,
        }
    }
}

/// What a floating pin resolved to, as hashed, and how `cigen explain` describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolution {
    pub value: String,
    pub described: String,
    /// The exact Node release a loose Node version resolved to (`22.12.0`), which the job must
    /// install: its generated `setup-node` reads it from the hash step's output.
    pub release: Option<String>,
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
    static PLANNED: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
}

/// Runs `f` with the Node releases a planner resolved (loose version → release tag), so a
/// planned job hashes, and installs, the release its plan hashed rather than one published
/// since (`cigen hash --node-releases`).
pub fn with_planned_node_releases<T>(
    releases: BTreeMap<String, String>,
    f: impl FnOnce() -> T,
) -> T {
    let previous = PLANNED.with(|current| current.replace(releases));
    let result = f();
    PLANNED.with(|current| current.replace(previous));
    result
}

/// The hash step's output that holds the release the Node version of the `node` module in
/// `path` resolved to (`node_release_<digest of the path>`). It's named by the module's path,
/// not its version, so a version changed without regenerating (`.nvmrc`, `engines.node`) still
/// reaches the generated setup-node; a job's `node` modules each have their own path.
pub fn node_release_output(path: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = hex::encode(Sha256::digest(path.as_bytes()));
    format!("node_release_{}", &digest[..12])
}

pub(super) fn planned_node_release(spec: &str) -> Option<String> {
    PLANNED.with(|current| current.borrow().get(spec).cloned())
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
            crate::report::warn(
                "unresolved_version",
                resolution.described.clone(),
                format!("warning: {}", resolution.described),
            );
        }
        return resolution;
    }
    if let Source::AsOf { channels, .. } | Source::Fixed { channels } = &source {
        channels.meet(pin);
    }
    let FloatingPin {
        toolchain, channel, ..
    } = pin;
    if toolchain == "node" {
        return node::resolve(channel, &source);
    }
    if toolchain == IMAGE {
        return image::resolve(channel, &source);
    }
    if toolchain == ACTION {
        return action::resolve(channel, &source);
    }
    match source {
        Source::Live => planned::live_rust(channel),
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
        release: None,
    }
}

thread_local! {
    static USED_ONCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How many values used once this thread has resolved, so a hasher can tell which pins
    /// got one.
    static USED_ONCE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many values used once this thread has resolved so far.
pub fn used_once_count() -> usize {
    USED_ONCE_COUNT.with(std::cell::Cell::get)
}

/// Whether anything hashed on this thread so far, a needed job's pins included, got a value
/// used once: a hash that holds one matches no other, the planner's included.
pub fn hashed_a_value_used_once() -> bool {
    USED_ONCE.with(std::cell::Cell::get)
}

/// A value no other run hashes, so no pass matches it and the job runs.
pub(super) fn unresolved(name: &str, error: &str) -> Resolution {
    USED_ONCE.with(|used| used.set(true));
    USED_ONCE_COUNT.with(|count| count.set(count.get() + 1));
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
        release: None,
    }
}

#[cfg(test)]
mod tests;
