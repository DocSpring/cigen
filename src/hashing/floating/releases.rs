//! The releases loose versions resolved to, by the hash step's outputs a module's setup step
//! reads, and the ones a planner hands a job (`cigen hash --node-releases`).

use std::cell::RefCell;
use std::collections::BTreeMap;

thread_local! {
    static PLANNED: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
}

/// Runs `f` with the releases a planner resolved (loose version → release tag; Python's, uv's
/// and Go's keyed by toolchain, `python:<version>`), so a planned job hashes, and installs, the
/// release its plan hashed rather than one published since (`cigen hash --node-releases`).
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
    release_output("node_release", path)
}

/// `<prefix>_<digest of path>`: the hash step's output for a module's release, named by its
/// path (`python_release_…`, `uv_release_…`, as `node_release_output`).
pub fn release_output(prefix: &str, path: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = hex::encode(Sha256::digest(path.as_bytes()));
    format!("{prefix}_{}", &digest[..12])
}

/// The hash step's output that holds the release the cargo tool `spec` of the `rust` module in
/// `path` resolved to (`cargo_tool_release_<digest>`), by the tool's name, not its version.
pub fn cargo_tool_output(path: &str, spec: &str) -> String {
    let name = spec.split_once('@').map_or(spec, |(name, _)| name);
    release_output("cargo_tool_release", &format!("{path}\n{name}"))
}

pub(super) fn planned_node_release(spec: &str) -> Option<String> {
    PLANNED.with(|current| current.borrow().get(spec).cloned())
}
