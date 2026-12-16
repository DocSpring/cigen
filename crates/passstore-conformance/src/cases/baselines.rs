//! `changed_from_main:` baselines (#837): keys of their own kind, which only a push to the
//! default branch itself may record and which a lookup reads from the trusted scope only.

use super::{check, token};
use crate::client::{Repository, Store};
use anyhow::Result;

const MAIN: &str = "refs/heads/main";

/// A baseline key for `job` at a commit, with this run's hash, and the pass key at that hash.
fn keys(store: &Store, job: &str) -> (String, String) {
    let pass = store.key(job);
    let hash = pass.rsplit('/').next().unwrap_or_default().to_string();
    let commit = crate::client::commit_sha(&format!("baseline {job}"));
    (format!("cigen-baseline/1/0/{job}/{commit}/{hash}"), pass)
}

/// Only a push to the default branch records a baseline: not a pull request, a push to another
/// trusted ref, or another event on the default branch.
pub fn only_the_default_branch(store: &Store) -> Result<()> {
    let id = store.repository(&Repository {
        default_branch: Some("main".into()),
        trusted_refs: vec!["refs/heads/release".into()],
        ..Repository::default()
    })?;
    let (key, _) = keys(store, "build");
    for (event, git_ref) in [
        ("pull_request", "refs/pull/1/merge"),
        ("push", "refs/heads/release"),
        ("push", "refs/heads/feature"),
        ("workflow_dispatch", MAIN),
        ("schedule", MAIN),
    ] {
        let theirs = token(store, id, event, git_ref)?;
        let status = store.record(&theirs, &key)?;
        check!(
            status == 403,
            "a {event} on {git_ref} recorded a baseline: {status}, not 403"
        );
    }
    let main = token(store, id, "push", MAIN)?;
    check!(
        store.scopes(&main, &key)?.is_empty(),
        "a refused baseline was kept"
    );
    check!(
        store.record(&main, &key)? == 201,
        "a push to main couldn't record a baseline"
    );
    let pr = token(store, id, "pull_request", "refs/pull/2/merge")?;
    check!(
        store.scopes(&pr, &key)? == ["trusted"],
        "a pull request can't read main's baseline as trusted"
    );
    Ok(())
}

/// A baseline is never a pass: the pass key at the same hash finds nothing, and a lookup
/// without a token gets no baseline, even of a public repository.
pub fn never_a_pass(store: &Store) -> Result<()> {
    let id = store.repository(&Repository {
        default_branch: Some("main".into()),
        public: true,
        ..Repository::default()
    })?;
    let (key, pass) = keys(store, "build");
    let main = token(store, id, "push", MAIN)?;
    check!(
        store.record(&main, &key)? == 201,
        "a push to main couldn't record a baseline"
    );
    check!(
        store.scopes(&main, &pass)?.is_empty(),
        "a baseline answered the pass key at its hash"
    );
    let (status, found) = store.lookup(None, &[&key], Some(id))?;
    check!(
        status != 200 || found.is_empty(),
        "a lookup without a token read a baseline"
    );
    Ok(())
}
