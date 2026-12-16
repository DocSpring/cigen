//! An action from another repository (`uses: actions/setup-node@v4`), resolved to the commit its
//! tag or branch points to now, so a job reruns when the ref moves to new code (STATUS known
//! problem 39). A full 40-hex commit is exact and needs no request.
//!
//! - One `ls-refs` request per ref (`ls_refs`), to `GITHUB_SERVER_URL`, and to github.com only
//!   when that server, asked without a token, has no such repository (an Enterprise Server
//!   takes those actions from github.com through GitHub Connect), cached for the process: a
//!   plan hashes every job in one, so a big workflow costs one request per distinct action ref.
//! - Each request has 2 s, and all of them together 10 s of request time: a slow or hung server
//!   makes the jobs that use its actions run, and never stalls a plan. Before hashing, every
//!   ref and file a job or plan needs is fetched in batches of 8 at once (#853), each batch's
//!   wall time counting once, so dozens of actions fit; hashing then reads the caches in order,
//!   so the order the answers arrive in changes nothing.
//! - A ref that can't be resolved (no network, a private repository without
//!   `CIGEN_ACTIONS_TOKEN`, a name that's both a tag and a branch, or neither) hashes a value
//!   used once, so the job runs, with a warning.
//! - Under a plan, the job hashes the commits its plan resolved (`CIGEN_ACTION_REFS`), so the
//!   plan's hash and the job's are the same even if a ref moves in between.

mod by_key;
pub(super) mod files;
mod ls_refs;

use super::{Resolution, Source, fixed, unresolved};
use ls_refs::Found;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A `file://` JSON object of `owner/repo@ref` → commit that stands in for every server (tests,
/// or a machine with no network). `"*"` is the commit of any ref it doesn't list.
const STAND_IN_VAR: &str = "CIGEN_ACTION_REFS_FILE";
/// A token that can read private or internal action repositories, sent as basic auth.
const TOKEN_VAR: &str = "CIGEN_ACTIONS_TOKEN";
const PER_REQUEST: Duration = Duration::from_secs(2);
const DEADLINE: Duration = Duration::from_secs(10);
const GITHUB: &str = "https://github.com";

/// Each ref's lookup, once per process.
static LOOKUPS: Mutex<BTreeMap<String, Result<String, String>>> = Mutex::new(BTreeMap::new());
/// How long this process's requests have taken together, for the overall deadline: a batch
/// sent in parallel counts its wall time once ([`in_parallel`]).
static SPENT: Mutex<Duration> = Mutex::new(Duration::ZERO);
/// When the batch of requests now running in parallel started, if one is.
static BATCH: Mutex<Option<Instant>> = Mutex::new(None);
/// How many requests a batch runs at once (#853).
const AT_ONCE: usize = 8;
thread_local! {
    /// How many requests this thread sent (tests check a pinned commit sends none).
    static REQUESTS: Cell<usize> = const { Cell::new(0) };
    static PLANNED: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
    static RESOLVED: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
    /// Whether a ref was resolved from a server, not taken from the plan.
    static SELF_RESOLVED: Cell<bool> = const { Cell::new(false) };
}

pub use by_key::{commit_now, moved_since_plan};

/// Runs `f` with the commits a planner resolved action refs to (`owner/repo@ref` → commit).
pub fn with_planned_action_refs<T>(refs: BTreeMap<String, String>, f: impl FnOnce() -> T) -> T {
    let previous = PLANNED.with(|current| current.replace(refs));
    let result = f();
    PLANNED.with(|current| current.replace(previous));
    result
}

/// Every action ref resolved on this thread since the last call, a needed job's included, with
/// its commit; then forgets them.
pub fn take_resolved_action_refs() -> BTreeMap<String, String> {
    RESOLVED.with(|resolved| std::mem::take(&mut *resolved.borrow_mut()))
}

/// Whether this thread resolved an action ref from a server rather than taking its plan's
/// commit: the ref may have moved since the plan, so the job's hash can differ from it.
pub fn resolved_an_action_ref_itself() -> bool {
    SELF_RESOLVED.with(Cell::get)
}

/// Whether `reference` is a full commit SHA, which `uses:` can name exactly.
pub fn is_commit(reference: &str) -> bool {
    reference.len() == 40 && reference.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The key cigen resolves for `uses:` text naming an action in another repository
/// (`owner/repo[/path]@ref` → `owner/repo@ref`), or `None` for a full commit, which is exact.
pub fn key(uses: &str) -> Option<String> {
    let (name, reference) = uses.split_once('@')?;
    let mut parts = name.split('/');
    let (owner, repository) = (parts.next()?, parts.next()?);
    (!is_commit(reference)).then(|| format!("{owner}/{repository}@{reference}"))
}

/// The commit an action ref (`owner/repo@ref`) points to, as the job's own pin resolves it (its
/// plan's commit, or the server's answer, cached), without a warning of its own: `None` when it
/// can't be resolved, which that pin already makes the job run for.
pub(super) fn commit_of(key: &str) -> Option<String> {
    let (repository, reference) = key.rsplit_once('@')?;
    if is_commit(reference) {
        return Some(reference.to_string());
    }
    let planned = PLANNED.with(|current| current.borrow().get(key).cloned());
    if let Some(commit) = planned.filter(|commit| is_commit(commit)) {
        return Some(commit);
    }
    cached(key, repository, reference).ok()
}

/// How many requests this thread has sent to resolve action refs.
#[cfg(test)]
fn requests() -> usize {
    REQUESTS.with(Cell::get)
}

/// The commit `key` (`owner/repo@ref`) points to, from `source`.
pub(super) fn resolve(key: &str, source: &Source) -> Resolution {
    let name = format!("action `{key}`");
    let Some((repository, reference)) = key.rsplit_once('@') else {
        return unresolved(&name, "it isn't `owner/repo@ref`");
    };
    if is_commit(reference) {
        return Resolution {
            value: reference.to_string(),
            described: format!("{name}, pinned to a commit"),
            release: None,
        };
    }
    match source {
        Source::Live => live(key, repository, reference, &name),
        // No server keeps where a ref pointed in the past, as no registry keeps a tag's.
        Source::AsOf { channels, .. } if channels.assume_fixed_images() => fixed(&name),
        Source::AsOf { .. } => unresolved(
            &name,
            "replay can't know where a ref pointed at a past commit",
        ),
        Source::Fixed { .. } => fixed(&name),
    }
}

fn live(key: &str, repository: &str, reference: &str, name: &str) -> Resolution {
    let planned = PLANNED.with(|current| current.borrow().get(key).cloned());
    if let Some(commit) = planned.filter(|commit| is_commit(commit)) {
        note(key, &commit);
        return Resolution {
            described: format!("{name} (commit {commit}, as the plan resolved it)"),
            value: commit,
            release: None,
        };
    }
    if PLANNED.with(|current| !current.borrow().is_empty()) {
        let message = format!(
            "the plan handed this job action refs, but not `{key}`, so the job resolves it itself, and its hash can differ from the plan's"
        );
        crate::report::warn(
            "unplanned_action_ref",
            message.clone(),
            format!("warning: {message}"),
        );
    }
    match cached(key, repository, reference) {
        Ok(commit) => {
            SELF_RESOLVED.with(|resolved| resolved.set(true));
            note(key, &commit);
            Resolution {
                described: format!("{name} (commit {commit}, where the ref points now)"),
                value: commit,
                release: None,
            }
        }
        Err(error) => {
            let resolution = unresolved(
                name,
                &format!(
                    "{error}; pin it to a full commit SHA to let the job skip, or set `{TOKEN_VAR}` for a private repository"
                ),
            );
            crate::report::warn(
                "unresolved_action_ref",
                resolution.described.clone(),
                format!("warning: {}", resolution.described),
            );
            resolution
        }
    }
}

/// The commits the job's plan resolved refs to.
pub(super) fn planned_refs() -> BTreeMap<String, String> {
    PLANNED.with(|current| current.borrow().clone())
}

/// Notes a ref a composite action uses in turn (#859) and its commit, as a top-level ref is
/// noted: the plan hands it on, and the job checks it again at its start. One its plan didn't
/// hand on was resolved by this job itself.
pub(super) fn note_nested(key: &str, commit: &str, planned: &BTreeMap<String, String>) {
    if planned.get(key).is_none_or(|planned| planned != commit) {
        SELF_RESOLVED.with(|resolved| resolved.set(true));
    }
    note(key, commit);
}

fn note(key: &str, commit: &str) {
    RESOLVED.with(|resolved| {
        resolved
            .borrow_mut()
            .insert(key.to_string(), commit.to_string())
    });
}

fn cached(key: &str, repository: &str, reference: &str) -> Result<String, String> {
    if let Some(url) = std::env::var(STAND_IN_VAR)
        .ok()
        .filter(|url| !url.is_empty())
    {
        return from_stand_in(&url, key);
    }
    if let Some(known) = LOOKUPS.lock().unwrap().get(key) {
        return known.clone();
    }
    let looked_up = lookup(repository, reference);
    LOOKUPS
        .lock()
        .unwrap()
        .insert(key.to_string(), looked_up.clone());
    looked_up
}

fn from_stand_in(url: &str, key: &str) -> Result<String, String> {
    let path = url
        .strip_prefix("file://")
        .ok_or_else(|| format!("`{STAND_IN_VAR}` must be a file:// URL, got `{url}`"))?;
    let text = std::fs::read_to_string(path).map_err(|error| format!("reading {path}: {error}"))?;
    let commits: BTreeMap<String, String> = serde_json::from_str(&text)
        .map_err(|error| format!("{path} isn't a JSON object of commits: {error}"))?;
    commits
        .get(key)
        .or_else(|| commits.get("*"))
        .cloned()
        .ok_or_else(|| format!("{path} has no commit for `{key}`"))
}

/// Asks the run's own server what `reference` points to in `repository`, and github.com only
/// when that server, asked without a token, has no such repository (an Enterprise Server takes
/// such an action from github.com through GitHub Connect). Any other answer from it (a refusal,
/// a timeout, garbage, or a 404 to the token, which may hide a private copy) leaves the ref
/// unresolved: the runner would use the server's own copy. The token goes only to the first
/// server asked.
fn lookup(repository: &str, reference: &str) -> Result<String, String> {
    let own = std::env::var("GITHUB_SERVER_URL")
        .ok()
        .map(|url| url.trim_end_matches('/').to_string())
        .filter(|url| !url.is_empty() && url != GITHUB);
    let token = std::env::var(TOKEN_VAR)
        .ok()
        .filter(|token| !token.is_empty());
    let servers: Vec<&str> = own.iter().map(String::as_str).chain([GITHUB]).collect();
    ask_servers(&servers, token, repository, reference)
}

/// [`lookup`] on `servers`, in order, with `token` for the first.
fn ask_servers(
    servers: &[&str],
    mut token: Option<String>,
    repository: &str,
    reference: &str,
) -> Result<String, String> {
    let mut missing = Vec::new();
    for &server in servers {
        let Some(timeout) = time_left() else {
            return Err(format!(
                "cigen stopped resolving action refs after {} s of requests",
                DEADLINE.as_secs()
            ));
        };
        REQUESTS.with(|sent| sent.set(sent.get() + 1));
        let with_token = token.is_some();
        let started = Instant::now();
        let answer = ls_refs::ask(
            server,
            repository,
            reference,
            token.take().as_deref(),
            timeout,
        );
        spend(started);
        match answer {
            Ok(Found::Commit(commit)) => return Ok(commit),
            Ok(Found::Both { tag, branch }) => {
                return Err(format!(
                    "`{reference}` is both a tag ({tag}) and a branch ({branch}) in {repository} on {server}, and cigen doesn't guess which one GitHub runs"
                ));
            }
            Ok(Found::Missing) => {
                return Err(format!(
                    "{server} has no tag or branch `{reference}` in {repository}"
                ));
            }
            // A server that got the token answers 404 for a private repository the token can't
            // read, and the runner would use that copy, not a same-named one on github.com.
            Ok(Found::NoRepository) if with_token => {
                return Err(format!(
                    "{server} has no repository {repository} that CIGEN_ACTIONS_TOKEN can read"
                ));
            }
            Ok(Found::NoRepository) => {
                missing.push(format!("{server} has no repository {repository}"))
            }
            Err(error) => return Err(format!("{error:#}")),
        }
    }
    Err(missing.join("; "))
}

/// The time the next request may take: its own limit, or what's left of the time all of this
/// process's requests may take together. Only time spent in requests counts, not hashing.
fn time_left() -> Option<Duration> {
    let batch = BATCH.lock().unwrap().map(|started| started.elapsed());
    let left = DEADLINE.checked_sub(*SPENT.lock().unwrap() + batch.unwrap_or_default())?;
    (!left.is_zero()).then(|| left.min(PER_REQUEST))
}

/// Counts a request that began at `started` toward the deadline, unless it's part of a batch,
/// whose wall time counts instead.
fn spend(started: Instant) {
    if BATCH.lock().unwrap().is_none() {
        *SPENT.lock().unwrap() += started.elapsed();
    }
}

/// `work` on each of `items`, at most [`AT_ONCE`] at a time, with the batch's wall time counted
/// once toward the deadline. Each result is in its item's place, whatever order they finish in.
pub(super) fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    if items.is_empty() {
        return Vec::new();
    }
    let started = Instant::now();
    *BATCH.lock().unwrap() = Some(started);
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<R>>> = Mutex::new(items.iter().map(|_| None).collect());
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(items.len()) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else { break };
                    let result = work(item);
                    results.lock().unwrap()[index] = Some(result);
                }
            });
        }
    });
    *BATCH.lock().unwrap() = None;
    *SPENT.lock().unwrap() += started.elapsed();
    (results.into_inner().unwrap().into_iter())
        .map(|result| result.expect("every item was worked on"))
        .collect()
}

/// Looks up every ref in `keys` (`owner/repo@ref`) that isn't a commit, its plan's or one
/// already looked up, in parallel (#853), so hashing them in turn afterwards sends no request.
pub(super) fn prefetch_refs(keys: &BTreeSet<String>) {
    if std::env::var(STAND_IN_VAR).is_ok_and(|url| !url.is_empty()) {
        return;
    }
    let planned = PLANNED.with(|current| current.borrow().clone());
    let pending: Vec<(&str, &str, &str)> = (keys.iter())
        .filter(|key| !planned.contains_key(*key))
        .filter(|key| !LOOKUPS.lock().unwrap().contains_key(*key))
        .filter_map(|key| {
            let (repository, reference) = key.rsplit_once('@')?;
            (!is_commit(reference)).then_some((key.as_str(), repository, reference))
        })
        .collect();
    in_parallel(&pending, |(key, repository, reference)| {
        cached(key, repository, reference)
    });
}

#[cfg(test)]
mod tests;
