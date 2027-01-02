//! Floating toolchains: a pin that names a moving target (Rust's `toolchain: stable`, `nightly`,
//! `1.80`; Node's `22`, `lts/*`, an `engines.node` range; an image tag; an action's tag or branch). Hashing the name would keep a job's
//! hash when a new release ships, so a job that only fails with the new release would keep
//! skipping. Instead the hash covers what the name resolves to: for Rust, the channel's current
//! manifest from the Rust dist server; for Node, Python, uv, Go, Deno and Temurin, the newest release it
//! takes in from the tool's release list.
//!
//! - A failed fetch never skips: the hash gets a value used once, so no pass matches it.
//! - Each channel, and Node's index, is fetched once per process, so hashing many jobs costs
//!   one request each.
//! - Replay resolves a pin as of each commit's date instead (`Source::AsOf`), or not at all
//!   with `--no-resolve` (`Source::Fixed`).

mod action;
mod action_images;
mod cargo_tool;
mod channel;
mod context;
mod deno;
mod fetch;
mod go;
mod image;
mod index;
mod java;
mod msrv;
mod node;
mod planned;
mod pypy;
mod pyspec;
mod python;
mod releases;
mod replay;
mod rust;
mod used_once;

pub use action::{
    commit_now as action_commit_now, is_commit as is_action_commit, key as action_key,
    moved_since_plan, resolved_an_action_ref_itself, take_resolved_action_refs,
    with_planned_action_refs,
};
pub use action_images::ACTION_IMAGES;
pub use cargo_tool::{CARGO_TOOL, check as check_cargo_tool};
pub use channel::from_file as rust_channel_from_file;
pub use channel::from_text as rust_channel_from_text;
pub use context::{ImageContext, image_context, with_image_context};
pub use deno::{DENO, check as check_deno_version};
pub(super) use fetch::fetch;
pub use go::{GO, check as check_go_version, parse as go_spec};
pub use image::{ImageRef, docker_hub_last_pushed, login_variable};
pub use index::{ManifestIndex, utc_date};
pub use java::TEMURIN;
pub use msrv::{RUST_MSRV, rust_msrv_output};
pub use node::{NodeIndex, NodeSpec, parse_spec as node_spec};
pub use planned::{
    is_checksum, resolved_a_rust_channel_itself, take_resolved_rust_channels,
    with_planned_rust_channels,
};
pub use python::{PYTHON, UV, check as check_python_version, planned_key};
use releases::planned_node_release;
pub use releases::{
    cargo_tool_output, node_release_output, release_output, with_planned_node_releases,
};
pub use replay::ReplayChannels;
pub(super) use used_once::unresolved;
pub use used_once::{hashed_a_value_used_once, used_once_count};

use serde::Serialize;
use std::cell::RefCell;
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
    /// For an action from another repository, the inputs its `uses:` step gives in `with:`, by
    /// lower-cased name: the literal value, or `None` for one cigen can't see (an expression).
    /// The check of its steps for downloads reads them (#937 review). Not hashed: the step's
    /// text already is.
    #[serde(skip)]
    pub given: Option<ActionInputs>,
    /// For an image, the login the job pulls it with, as the config writes it, which the
    /// digest lookup reads from the environment (#952). Not hashed: a login doesn't change
    /// what the job runs.
    #[serde(skip)]
    pub login: Option<WrittenLogin>,
}

/// A registry login as the config writes it: a username, and a password that names a secret
/// (`$REGISTRY_PASSWORD`, `${{ env.REGISTRY_PASSWORD }}`) and never holds one. Either may be
/// an environment variable's name, which only `cigen hash` reads, from the step it runs in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct WrittenLogin {
    pub username: String,
    pub password: String,
}

/// The inputs a step gives an action in `with:` ([`FloatingPin::given`]).
pub type ActionInputs = std::collections::BTreeMap<String, Option<String>>;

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
            given: None,
            login: None,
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
            given: None,
            login: None,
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
            given: None,
            login: None,
        }
    }

    /// The image pin with the login the job pulls it with.
    pub fn with_login(mut self, login: Option<WrittenLogin>) -> Self {
        if self.toolchain == IMAGE {
            self.login = login;
        }
        self
    }

    /// An action from another repository by tag or branch, as `owner/repo@ref` (`action_key`),
    /// resolved to the commit the ref points to.
    pub fn action(key: String) -> Self {
        Self {
            toolchain: ACTION.to_string(),
            channel: key,
            output: None,
            host: None,
            given: None,
            login: None,
        }
    }

    /// The images a Docker action from another repository runs (`owner/repo[/path]@ref`, as
    /// written), looked up by digest at the commit its ref points to (#851).
    pub fn action_images(uses: String, given: ActionInputs) -> Self {
        Self {
            toolchain: ACTION_IMAGES.to_string(),
            channel: uses,
            output: None,
            host: None,
            given: Some(given),
            login: None,
        }
    }

    /// The Node version of the `node` module in `path`, already checked with `node_spec`.
    pub fn node(spec: String, path: &str) -> Self {
        Self {
            toolchain: "node".to_string(),
            channel: spec,
            output: Some(node_release_output(path)),
            host: None,
            given: None,
            login: None,
        }
    }

    /// The Go version of the `go` module in `path`, already checked with `check_go_version`.
    pub fn go(spec: String, path: &str) -> Self {
        Self {
            toolchain: GO.to_string(),
            channel: spec,
            output: Some(release_output("go_release", path)),
            host: None,
            given: None,
            login: None,
        }
    }

    /// The Deno version of the `deno` module in `path`, already checked with
    /// `check_deno_version`.
    pub fn deno(spec: String, path: &str) -> Self {
        Self {
            toolchain: DENO.to_string(),
            channel: spec,
            output: Some(release_output("deno_release", path)),
            host: None,
            given: None,
            login: None,
        }
    }

    /// The Temurin version of the `java` module in `path`, a loose one the hash resolves.
    pub fn temurin(spec: String, path: &str) -> Self {
        Self {
            toolchain: TEMURIN.to_string(),
            channel: spec,
            output: Some(release_output("java_release", path)),
            host: None,
            given: None,
            login: None,
        }
    }

    /// The Python (`toolchain` `python`) or uv (`uv`) version of the `python` module in `path`,
    /// already checked with `check_python_version`.
    pub fn python(toolchain: &str, spec: String, path: &str) -> Self {
        Self {
            toolchain: toolchain.to_string(),
            channel: spec,
            output: Some(release_output(&format!("{toolchain}_release"), path)),
            host: None,
            given: None,
            login: None,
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
}

/// Runs `f` with floating pins resolved from `source`.
pub fn with_source<T>(source: Source, f: impl FnOnce() -> T) -> T {
    let previous = SOURCE.with(|current| current.replace(source));
    let result = f();
    SOURCE.with(|current| current.replace(previous));
    result
}

/// The thread's source, which command inputs (`super::command`) resolve from too.
pub(in crate::hashing) fn current_source() -> Source {
    SOURCE.with(|current| current.borrow().clone())
}

/// Sends, in parallel (#853), the requests resolving `pins` would send one at a time: each
/// action's ref, then each remote action's files at its commit. The answers fill the caches
/// that [`resolve`] reads, so the result is the same whatever order they arrive in, and many
/// actions fit the time all of the requests may take together. Only a live source asks.
pub fn prefetch(pins: &[FloatingPin]) {
    if !matches!(current_source(), Source::Live) {
        return;
    }
    let mut keys: std::collections::BTreeSet<String> = (pins.iter())
        .filter(|pin| pin.toolchain == ACTION)
        .map(|pin| pin.channel.clone())
        .collect();
    let remote: Vec<&str> = (pins.iter())
        .filter(|pin| pin.toolchain == ACTION_IMAGES)
        .map(|pin| pin.channel.as_str())
        .collect();
    keys.extend(remote.iter().filter_map(|uses| action_key(uses)));
    action::prefetch_refs(&keys);
    action_images::prefetch(&remote);
}

/// [`prefetch`] for every action from another repository that `steps` (a config's jobs' and
/// commands' steps, as JSON) use, for a plan that hashes many jobs: one batch for all of them,
/// not one a job. A `uses:` with a parameter or an expression in it is left to its job.
pub fn prefetch_steps(steps: &[serde_json::Value]) {
    fn collect(value: &serde_json::Value, into: &mut std::collections::BTreeSet<String>) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, value) in map {
                    match (key.as_str(), value.as_str()) {
                        ("uses", Some(uses)) if is_remote_uses(uses) => {
                            into.insert(uses.to_string());
                        }
                        _ => collect(value, into),
                    }
                }
            }
            serde_json::Value::Array(items) => items.iter().for_each(|item| collect(item, into)),
            _ => {}
        }
    }
    let mut uses = std::collections::BTreeSet::new();
    steps.iter().for_each(|value| collect(value, &mut uses));
    let pins: Vec<FloatingPin> = (uses.into_iter())
        .flat_map(|uses| {
            let ref_pin = action_key(&uses).map(FloatingPin::action);
            ref_pin
                .into_iter()
                .chain([FloatingPin::action_images(uses, ActionInputs::new())])
        })
        .collect();
    prefetch(&pins);
}

/// Whether `uses` names an action in another repository by a literal ref.
fn is_remote_uses(uses: &str) -> bool {
    let Some((name, reference)) = uses.split_once('@') else {
        return false;
    };
    !reference.is_empty()
        && !uses.contains("<<")
        && !uses.contains("${{")
        && name.split('/').count() >= 2
        && (name.split('/'))
            .all(|part| !part.is_empty() && part != "." && part != ".." && part != "$")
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
    if toolchain == GO {
        return go::resolve(channel, &source);
    }
    if toolchain == DENO {
        return deno::resolve(channel, &source);
    }
    if toolchain == TEMURIN {
        return java::resolve(channel, &source);
    }
    if toolchain == PYTHON || toolchain == UV {
        return python::resolve(toolchain, channel, &source);
    }
    if toolchain == RUST_MSRV {
        return msrv::resolve(channel);
    }
    if toolchain == CARGO_TOOL {
        return cargo_tool::resolve(channel, &source);
    }
    if toolchain == IMAGE {
        return image::resolve(channel, pin.login.as_ref(), &source);
    }
    if toolchain == ACTION {
        return action::resolve(channel, &source);
    }
    if toolchain == ACTION_IMAGES {
        return action_images::resolve(channel, pin.given.as_ref(), &source);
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

#[cfg(test)]
mod tests;
