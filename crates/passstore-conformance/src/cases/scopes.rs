//! Scopes: the store decides them from the token, never the request.

use super::{check, token, with_main};
use crate::client::{Repository, Store};
use anyhow::Result;
use cigen_passstore::RECORDING_EVENTS;

const PR: &str = "refs/pull/1/merge";
const MAIN: &str = "refs/heads/main";

pub fn own_scope(store: &Store) -> Result<()> {
    let id = with_main(store)?;
    let key = store.key("test");
    let pr = token(store, id, "pull_request", PR)?;
    let main = token(store, id, "push", MAIN)?;
    let other_pr = token(store, id, "pull_request", "refs/pull/2/merge")?;
    let status = store.record(&pr, &key)?;
    check!(
        status == 201,
        "a pull request's first record answered {status}, not 201"
    );
    check!(
        store.scopes(&main, &key)?.is_empty(),
        "main read a pull request's pass"
    );
    check!(
        store.scopes(&other_pr, &key)?.is_empty(),
        "a pull request read another's pass"
    );
    check!(
        store.scopes(&pr, &key)? == ["ref"],
        "the pull request can't read its own pass"
    );

    let status = store.record(&main, &key)?;
    check!(
        status == 201,
        "main's first record answered {status}, not 201"
    );
    let scopes = store.scopes(&other_pr, &key)?;
    check!(
        scopes == ["trusted"],
        "a pull request reads main's pass as {scopes:?}"
    );
    let scopes = store.scopes(&pr, &key)?;
    check!(
        scopes == ["ref"],
        "a lookup reads its own scope first, not {scopes:?}"
    );
    // A record is never changed: recording again is a 200.
    let status = store.record(&main, &key)?;
    check!(
        status == 200,
        "recording a key again answered {status}, not 200"
    );
    Ok(())
}

pub fn from_the_token(store: &Store) -> Result<()> {
    let id = with_main(store)?;
    let key = store.key("build");
    let pr = token(store, id, "pull_request", PR)?;
    // The body says `refs/heads/main` and `forged`.
    let status = store.record(&pr, &key)?;
    check!(status == 201, "the record answered {status}, not 201");
    let (_, passes) = store.lookup(Some(&pr), &[&key], None)?;
    let pass = passes
        .first()
        .ok_or_else(|| anyhow::anyhow!("the pass isn't found"))?;
    check!(
        pass.git_ref == PR,
        "the pass's ref is {:?}, the body's, not the token's",
        pass.git_ref
    );
    check!(
        pass.sha != "forged",
        "the pass's sha is the body's, not the token's"
    );
    check!(
        pass.scope == "ref",
        "a pull request's record went to {:?}",
        pass.scope
    );
    Ok(())
}

pub fn recording_events(store: &Store) -> Result<()> {
    let id = with_main(store)?;
    // On `main`, each of these runs the default branch's workflow on input it doesn't control.
    for event in [
        "pull_request_target",
        "workflow_run",
        "issue_comment",
        "check_run",
        "deployment_status",
        "repository_dispatch",
    ] {
        let untrusted = token(store, id, event, MAIN)?;
        let status = store.record(&untrusted, &store.key(event))?;
        check!(
            status == 403,
            "a `{event}` run's record answered {status}, not 403"
        );
    }
    // Each of these may record; only the push is trusted, the rest go to main's ref scope.
    let mut keys = Vec::new();
    for event in RECORDING_EVENTS {
        let run = token(store, id, event, MAIN)?;
        let key = store.key(&format!("ev-{event}"));
        let status = store.record(&run, &key)?;
        check!(
            status == 201,
            "a `{event}` run's record answered {status}, not 201"
        );
        keys.push(key);
    }
    let reader = token(store, id, "pull_request", PR)?;
    let asked: Vec<&str> = keys.iter().map(String::as_str).collect();
    let (_, passes) = store.lookup(Some(&reader), &asked, None)?;
    let found: Vec<&str> = passes.iter().map(|pass| pass.key.as_str()).collect();
    check!(
        found == [store.key("ev-push")],
        "trusted passes from {found:?}, not only the push"
    );
    Ok(())
}

pub fn trusted_refs(store: &Store) -> Result<()> {
    let id = with_main(store)?;
    let release = token(store, id, "push", "refs/heads/release")?;
    let reader = token(store, id, "pull_request", PR)?;
    let (before, after) = (store.key("before"), store.key("after"));
    check!(
        store.record(&release, &before)? == 201,
        "a release push couldn't record"
    );
    store.update(
        id,
        &Repository {
            default_branch: Some("main".into()),
            trusted_refs: vec!["refs/heads/release".into()],
            ..Repository::default()
        },
    )?;
    check!(
        store.record(&release, &after)? == 201,
        "a trusted release push couldn't record"
    );
    let (_, passes) = store.lookup(Some(&reader), &[&before, &after], None)?;
    let found: Vec<&str> = passes.iter().map(|pass| pass.key.as_str()).collect();
    check!(
        found == [after.as_str()],
        "trusted passes for {found:?}: only the one after trusting"
    );

    // Without a default branch, even a push to main gets a ref scope.
    let unknown = store.repository(&Repository::default())?;
    let push = token(store, unknown, "push", MAIN)?;
    check!(
        store.record(&push, &before)? == 201,
        "an unconfigured repository's push can't record"
    );
    let reader = token(store, unknown, "pull_request", PR)?;
    check!(
        store.scopes(&reader, &before)?.is_empty(),
        "a push was trusted with no default branch"
    );
    Ok(())
}

pub fn apart(store: &Store) -> Result<()> {
    let (one, two) = (with_main(store)?, with_main(store)?);
    let key = store.key("apart");
    let main = token(store, one, "push", MAIN)?;
    check!(store.record(&main, &key)? == 201, "main couldn't record");
    let other = token(store, two, "push", MAIN)?;
    check!(
        store.scopes(&other, &key)?.is_empty(),
        "another repository read the pass"
    );
    // A pull request's ref scope is its repository's own: another repository's pull request with
    // the same number reads nothing.
    let key = store.key("apart-ref");
    let theirs = token(store, one, "pull_request", PR)?;
    check!(
        store.record(&theirs, &key)? == 201,
        "a pull request couldn't record"
    );
    let ours = token(store, two, "pull_request", PR)?;
    check!(
        store.scopes(&ours, &key)?.is_empty(),
        "another repository's pull request read the pass"
    );
    Ok(())
}
