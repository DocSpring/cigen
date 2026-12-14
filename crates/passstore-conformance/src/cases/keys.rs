//! Keys and bodies: a pass answers only its own key, and a record's body never picks where it goes.

use super::{check, token, with_main};
use crate::client::Store;
use anyhow::Result;
use serde_json::json;

const MAIN: &str = "refs/heads/main";

/// A pass answers its exact key only: not one that differs in the hash, the generation, the
/// scheme or the job's case (a store that matched keys by a prefix, or case-insensitively as a
/// database's default collation can, would skip jobs whose inputs changed).
pub fn exact(store: &Store) -> Result<()> {
    let id = with_main(store)?;
    let main = token(store, id, "push", MAIN)?;
    let key = store.key("test");
    check!(store.record(&main, &key)? == 201, "main couldn't record");
    check!(
        store.scopes(&main, &key)? == ["trusted"],
        "main can't read its own pass"
    );
    let hash = key.rsplit('/').next().unwrap_or_default();
    let other_hash: String = hash
        .chars()
        .map(|c| if c == '0' { '1' } else { '0' })
        .collect();
    let others = [
        format!("cigen/1/0/test/{other_hash}"),
        format!("cigen/1/1/test/{hash}"),
        format!("cigen/2/0/test/{hash}"),
        format!("cigen/1/0/Test/{hash}"),
        format!("cigen/1/0/TEST/{hash}"),
        format!("cigen/1/0/tes/{hash}"),
        format!("cigen/1/0/test-2/{hash}"),
    ];
    for other in &others {
        let scopes = store.scopes(&main, other)?;
        check!(
            scopes.is_empty(),
            "the pass for {key} answered {other} as {scopes:?}"
        );
    }
    Ok(())
}

/// A record's body names no repository or scope the store uses: a push to one repository's main
/// that names another repository writes nothing there, and a pull request that asks for the
/// trusted scope writes its own.
pub fn body_picks_nothing(store: &Store) -> Result<()> {
    let (one, two) = (with_main(store)?, with_main(store)?);
    let key = store.key("body");
    let main = token(store, one, "push", MAIN)?;
    let body = json!({
        "key": key, "job": "body", "sha": "forged", "ref": MAIN,
        "repository_id": two, "repository_owner_id": two, "scope": "trusted",
    });
    let (status, _) = store.post(
        "v1/record",
        Some(&format!("Bearer {main}")),
        &body.to_string(),
    )?;
    check!(
        status == 201 || status == 400,
        "a record naming another repository answered {status}, not 201 or 400"
    );
    for (event, git_ref) in [("push", MAIN), ("pull_request", "refs/pull/1/merge")] {
        let theirs = token(store, two, event, git_ref)?;
        check!(
            store.scopes(&theirs, &key)?.is_empty(),
            "a record's body wrote a pass into another repository"
        );
    }

    let key = store.key("scope");
    let pr = token(store, one, "pull_request", "refs/pull/1/merge")?;
    let body =
        json!({ "key": key, "job": "scope", "sha": "forged", "ref": MAIN, "scope": "trusted" });
    let (status, _) = store.post(
        "v1/record",
        Some(&format!("Bearer {pr}")),
        &body.to_string(),
    )?;
    check!(
        status == 201,
        "a pull request's record answered {status}, not 201"
    );
    let other_pr = token(store, one, "pull_request", "refs/pull/2/merge")?;
    check!(
        store.scopes(&other_pr, &key)?.is_empty(),
        "a record's body made a pull request's pass trusted"
    );
    Ok(())
}
