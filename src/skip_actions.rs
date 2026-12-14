//! cigen's two local composite actions for GitHub's in-job skip (#628): `skip-start`, which
//! hashes a job's inputs, looks its pass up and says whether its steps run, and `skip-end`, which
//! records its pass. `cigen generate` writes them beside the shared scripts (`.github/cigen/`),
//! and each job that uses them carries two `uses:` steps in place of six.
//!
//! The workflow passes `skip-start` the digest of both files as generated ([`digest`]). Its
//! hash step (`cigen hash --skip-actions <digest>`) reads the files from the checkout, fails the
//! job when either is missing or differs (a hand edit, or files from another `cigen generate`),
//! and adds the digest to the job's hash ([`mix`]), so a change to what the actions do moves
//! every hash that depends on them, whatever cigen's version.
//!
//! The provider decides which jobs use them ([`uses_actions`]); `cigen plan` and `cigen explain`
//! use the same decision, so they name the hash CI computes.

use crate::plugin::protocol::JobDefinition;
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::path::Path;

/// The directory of the action that starts a job's skip, from the repository's root.
pub const START: &str = ".github/cigen/skip-start";

/// The directory of the action that records a job's pass, from the repository's root.
pub const END: &str = ".github/cigen/skip-end";

/// The action file in an action's directory.
pub fn file(dir: &str) -> String {
    format!("{dir}/action.yml")
}

/// Whether a checkout with these options holds this generation's files at the workspace's root:
/// every option is one cigen knows leaves them there
/// ([`leaves_root`]). Any other (`ref`, `repository`, `path`,
/// `github-server-url`, `sparse-checkout`, `filter`, or an option cigen doesn't know) may leave
/// the shared files out, or put another commit's there (a pull request's head, under
/// `pull_request_target`).
pub fn checkout_holds_root<'a>(mut options: impl Iterator<Item = &'a String>) -> bool {
    options.all(|key| leaves_root(key))
}

/// Whether a checkout with option `key` still holds this commit's files, `.github/cigen/` among
/// them, at the workspace's root, whatever its value: credentials and logging, history and
/// cleaning, `lfs` and `submodules`.
fn leaves_root(key: &str) -> bool {
    use crate::checkout_options::{HISTORY_AND_CLEAN, KEEP_FILES};
    [KEEP_FILES, HISTORY_AND_CLEAN, &["lfs", "submodules"]]
        .iter()
        .any(|list| list.contains(&key))
}

/// Whether `job`'s steps can run the files under `.github/cigen/` from its checkout: it runs on
/// a platform cigen knows, and its checkout options leave this generation's files at the
/// workspace's root. Windows counts: `.github/cigen/.gitattributes` (`* text eol=lf`) gives those
/// files LF line endings in every checkout, whatever `core.autocrlf` says, and the steps run them
/// with Git for Windows' `sh` and `bash`.
pub fn shared_files(job: &JobDefinition) -> bool {
    let known = crate::planning::runner_platforms(job)
        .iter()
        .all(Option::is_some);
    known && checkout_holds_root(job.checkout.keys())
}

/// Whether every run of `job` is on a known platform other than Windows.
fn off_windows(job: &JobDefinition) -> bool {
    crate::planning::runner_platforms(job)
        .iter()
        .all(|platform| {
            platform
                .as_ref()
                .is_some_and(|platform| platform.os != crate::schema::RunnerOs::Windows)
        })
}

/// Whether `job` checks its own pass with the skip actions: it has a skip flow, the planner
/// doesn't plan it (`planned`; a planned GitHub matrix's entries hash with the plan's values, in
/// steps of their own), its checkout holds the actions ([`shared_files`]), and it doesn't run on
/// Windows, where the actions' `shell: sh` steps are untested. Any other job with a skip flow
/// carries the steps inline.
pub fn uses_actions(job: &JobDefinition, planned: bool) -> bool {
    job.skip_flow && !planned && shared_files(job) && off_windows(job)
}

/// The digest of the two action files' contents, as the workflow passes it and
/// `cigen hash --skip-actions` checks it. Line endings count as LF, as `generated::mark` reads
/// a file a Windows checkout gave CRLF.
pub fn digest(start: &str, end: &str) -> String {
    let mut hasher = Sha256::new();
    for (name, content) in [("skip-start", start), ("skip-end", end)] {
        let content = content.replace("\r\n", "\n");
        hasher.update(format!("{name} {}\n", content.len()));
        hasher.update(content);
    }
    hex::encode(hasher.finalize())
}

/// The digest of the action files under `root`. Fails, naming the file, when one is missing.
pub fn read_digest(root: &Path) -> Result<String> {
    let read = |dir: &str| {
        let path = file(dir);
        std::fs::read_to_string(root.join(&path)).with_context(|| {
            format!(
                "cigen's skip action `{path}` is missing or unreadable: run `cigen generate` and commit .github/"
            )
        })
    };
    Ok(digest(&read(START)?, &read(END)?))
}

/// `hash` with the actions' digest added: the hash of a job that uses them.
pub fn mix(hash: &str, digest: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("{hash}\nskip actions {digest}\n"));
    hex::encode(hasher.finalize())
}

/// `hash` mixed with the digest of the action files under `root`, after checking that digest is
/// `expected`, the one the workflow was generated with. Fails when a file is missing or differs.
pub fn check_and_mix(hash: &str, root: &Path, expected: &str) -> Result<String> {
    let found = read_digest(root)?;
    if found != expected {
        bail!(
            "cigen's skip actions ({} and {}) aren't the ones this workflow was generated with \
             (digest {found}, where the workflow expects {expected}): they were edited by hand, or \
             come from another `cigen generate`. Run `cigen generate` and commit .github/ \
             (the workflows and .github/cigen/ together).",
            file(START),
            file(END)
        );
    }
    Ok(mix(hash, &found))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, start: &str, end: &str) {
        for (dir, content) in [(START, start), (END, end)] {
            let path = root.join(file(dir));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
    }

    #[test]
    fn the_digest_covers_both_files_and_where_one_ends() {
        let base = digest("a", "b");
        assert_ne!(base, digest("a", "c"));
        assert_ne!(base, digest("c", "b"));
        assert_ne!(digest("ab", ""), digest("a", "b"));
        assert_eq!(digest("a\r\nb", "c"), digest("a\nb", "c"));
    }

    #[test]
    fn an_edited_action_moves_the_hash() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "start: one\n", "end: one\n");
        let expected = digest("start: one\n", "end: one\n");
        let before = check_and_mix("abc", dir.path(), &expected).unwrap();
        assert_ne!(before, "abc");
        write(dir.path(), "start: two\n", "end: one\n");
        let edited = digest("start: two\n", "end: one\n");
        let after = check_and_mix("abc", dir.path(), &edited).unwrap();
        assert_ne!(before, after);
    }

    #[test]
    fn a_missing_or_different_action_fails() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "start: one\n", "end: one\n");
        let expected = digest("start: one\n", "end: one\n");
        write(dir.path(), "start: old\n", "end: one\n");
        let error = check_and_mix("abc", dir.path(), &expected)
            .unwrap_err()
            .to_string();
        assert!(error.contains("edited by hand"), "{error}");
        std::fs::remove_file(dir.path().join(file(END))).unwrap();
        let error = format!(
            "{:#}",
            check_and_mix("abc", dir.path(), &expected).unwrap_err()
        );
        assert!(error.contains("skip-end/action.yml` is missing"), "{error}");
    }
}
