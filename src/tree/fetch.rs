//! The one fetch planning makes: a blob a partial clone lacks, from its promisor remote.
//!
//! It first tries whatever credentials git already has: actions/checkout leaves its token in
//! `.git/config` unless `persist-credentials: false`. When that fails and `CIGEN_CHECKOUT_TOKEN`
//! is set, it tries once more with the token as an HTTP header, and only:
//!
//! - to an `https://` remote (never `http://`, ssh or a path);
//! - scoped to that remote's exact URL (`http.<url>.extraheader`), with redirects off, so no
//!   other host gets it;
//! - through `GIT_CONFIG_COUNT` and the next `GIT_CONFIG_KEY_<n>` and `GIT_CONFIG_VALUE_<n>`
//!   in that one git's environment: never on its command line, where other users could read
//!   it, and never written to `.git/config`.

mod bisect;

use base64::Engine;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Fetches that failed in this process, by repository and blob: a fetch that failed (no
/// credentials, a refused token) fails the same way a moment later, so each missing blob is
/// tried once per run, however many times planning reads it.
static FAILED: Mutex<BTreeMap<(PathBuf, String), String>> = Mutex::new(BTreeMap::new());

/// The variable that holds a token for the fetch, when the checkout left none.
pub const TOKEN_VAR: &str = "CIGEN_CHECKOUT_TOKEN";

/// How many blobs one `git fetch` names, so its command line stays well inside the system's limit.
const PER_FETCH: usize = 1000;

/// Fetches the blobs `oids` into the repository at `top`, in as few fetches as the command line
/// allows, or says why it couldn't. A blob whose fetch failed earlier in this process isn't
/// tried again.
pub fn fetch(top: &Path, oids: &[String]) -> Result<(), String> {
    let remote = promisor(top)?;
    let mut earlier = None;
    let mut wanted = Vec::new();
    {
        let failed = FAILED.lock().map_err(|_| "a fetch panicked".to_string())?;
        for oid in oids {
            match failed.get(&(top.to_path_buf(), oid.clone())) {
                Some(why) => earlier = Some(why.clone()),
                None => wanted.push(oid.as_str()),
            }
        }
    }
    let mut result = earlier.map_or(Ok(()), Err);
    for chunk in wanted.chunks(PER_FETCH) {
        let failures = bisect::fetch(chunk, &mut |oids| attempt(top, &remote, oids));
        if let Some((_, why)) = failures.first() {
            result = Err(why.clone());
        }
        if let Ok(mut failed) = FAILED.lock() {
            for (oid, why) in failures {
                failed.insert((top.to_path_buf(), oid.to_string()), why);
            }
        }
    }
    result
}

/// Whether cigen runs in a CircleCI job, which sets `CIRCLECI=true`.
fn on_circleci() -> bool {
    std::env::var("CIRCLECI").is_ok_and(|value| value == "true")
}

fn attempt(top: &Path, remote: &str, oids: &[&str]) -> Result<(), String> {
    let first = run(top, remote, oids, None)?;
    let Some(failed) = first else {
        return Ok(());
    };
    let token = std::env::var(TOKEN_VAR)
        .ok()
        .filter(|token| !token.is_empty());
    let Some(token) = token else {
        return Err(if on_circleci() {
            format!(
                "fetching its blob from `{remote}` failed ({failed}); on CircleCI the sparse setup \
                 checkout fetches with the project's checkout key (`$CHECKOUT_KEY`): check the \
                 project has one that can read the repository (Project Settings, SSH Keys), or, \
                 for an https:// remote, set `{TOKEN_VAR}` to a token that can read it"
            )
        } else {
            format!(
                "fetching its blob from `{remote}` failed ({failed}); if the checkout left no \
                 credentials (`persist-credentials: false`), set `{TOKEN_VAR}` to a token that can \
                 read the repository"
            )
        });
    };
    let url = remote_url(top, remote)?;
    let Some(scope) = https_scope(&url) else {
        return Err(format!(
            "fetching its blob from `{remote}` failed ({failed}), and `{TOKEN_VAR}` is sent only to \
             an https:// remote, not `{url}`"
        ));
    };
    match run(top, remote, oids, Some((&scope, &token)))? {
        None => Ok(()),
        Some(failed) => Err(format!(
            "fetching its blob from `{remote}` failed, with `{TOKEN_VAR}` too ({failed})"
        )),
    }
}

/// The partial clone's promisor remote: the one remote with `remote.<name>.promisor` true or a
/// `remote.<name>.partialclonefilter`.
fn promisor(top: &Path) -> Result<String, String> {
    let output = crate::git::command(top)
        .args([
            "config",
            "--get-regexp",
            r"^remote\..*\.(promisor|partialclonefilter)$",
        ])
        .output()
        .map_err(|error| format!("git config didn't run: {error}"))?;
    let mut names = BTreeSet::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        let Some(rest) = key.strip_prefix("remote.") else {
            continue;
        };
        let Some((name, setting)) = rest.rsplit_once('.') else {
            continue;
        };
        let promises = match setting {
            "promisor" => matches!(
                value.to_ascii_lowercase().as_str(),
                "true" | "yes" | "on" | "1"
            ),
            _ => true,
        };
        if promises {
            names.insert(name.to_string());
        }
    }
    let mut names = names.into_iter();
    match (names.next(), names.next()) {
        (Some(name), None) => Ok(name),
        (None, _) => Err(
            "its blob isn't in this clone, and no remote is a promisor remote to fetch it from \
             (`remote.<name>.promisor`)"
                .to_string(),
        ),
        (Some(first), Some(second)) => Err(format!(
            "its blob isn't in this clone, and more than one remote is a promisor remote (`{first}`, \
             `{second}`), so cigen can't tell which to fetch it from"
        )),
    }
}

fn remote_url(top: &Path, remote: &str) -> Result<String, String> {
    let output = crate::git::command(top)
        .args(["remote", "get-url", "--", remote])
        .output()
        .map_err(|error| format!("git remote didn't run: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "`git remote get-url {remote}` failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// `url` as the scope of an `http.<url>.*` setting, if it's https: scheme and host in lower
/// case, any user name and password dropped, the default port dropped, no trailing `/`. `None`
/// for any other scheme.
pub fn https_scope(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = host.strip_suffix(":443").unwrap_or(host);
    if host.is_empty() {
        return None;
    }
    let path = path.trim_end_matches('/');
    let mut scope = format!("https://{}", host.to_ascii_lowercase());
    if !path.is_empty() {
        scope.push('/');
        scope.push_str(path);
    }
    Some(scope)
}

/// One `git fetch` of `oids` from `remote`: `None` when it worked, else its error. With `auth`
/// (scope, token), the token goes in as that scope's extra header, in the environment only,
/// after any `GIT_CONFIG_COUNT` entries the environment already has (a CI step's
/// `safe.directory`), which it keeps.
fn run(
    top: &Path,
    remote: &str,
    oids: &[&str],
    auth: Option<(&str, &str)>,
) -> Result<Option<String>, String> {
    let mut command = crate::git::command(top);
    command
        .args([
            "-c",
            "http.followRedirects=false",
            // A fetch would otherwise start `git maintenance` (auto gc) in the user's repository.
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
            // A blob by its ID needs no negotiation, and the local branch a checkout leaves
            // (`checkout -B`) mustn't be offered as a "have" the server then walks from.
            "-c",
            "fetch.negotiationAlgorithm=noop",
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            "--recurse-submodules=no",
            "--filter=blob:none",
            // The IDs on stdin, one a line: a thousand would pass Windows' 32 KB command line.
            "--stdin",
            "--",
            remote,
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        // Never ask a person for a password: there's nobody to answer in CI.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C");
    if let Some((scope, token)) = auth {
        let basic =
            base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{token}"));
        let at: usize = std::env::var("GIT_CONFIG_COUNT")
            .ok()
            .and_then(|count| count.trim().parse().ok())
            .unwrap_or(0);
        command
            .env("GIT_CONFIG_COUNT", (at + 1).to_string())
            .env(
                format!("GIT_CONFIG_KEY_{at}"),
                format!("http.{scope}.extraheader"),
            )
            .env(
                format!("GIT_CONFIG_VALUE_{at}"),
                format!("AUTHORIZATION: basic {basic}"),
            );
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("git fetch didn't run: {error}"))?;
    let mut ids = oids.join("\n");
    ids.push('\n');
    let stdin = child.stdin.take().expect("stdin is piped");
    if let Err(error) = feed(stdin, ids.as_bytes()) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("git fetch didn't finish: {error}"))?;
    if output.status.success() {
        return Ok(None);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let first = stderr
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("no message");
    Ok(Some(first.trim().to_string()))
}

/// Writes the object IDs to git fetch's stdin, then closes it. git reads every refspec before it
/// fetches, so this can't wait on its output. A git that ended before reading them (it failed at
/// once) has closed the pipe: that's a failed fetch, whose error is on its stderr, so the token's
/// try still follows, not an error of its own (#598).
fn feed(mut stdin: impl std::io::Write, ids: &[u8]) -> Result<(), String> {
    match stdin.write_all(ids) {
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => {
            Err(format!("writing the object IDs to git fetch: {error}"))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
