//! Lookups without a token, as a fork pull request's job makes, and the repository a token names.

use super::{check, token};
use crate::client::{Repository, Store};
use anyhow::Result;
use serde_json::json;

fn known(store: &Store, public: bool) -> Result<u64> {
    store.repository(&Repository {
        default_branch: Some("main".into()),
        public,
        ..Repository::default()
    })
}

pub fn public(store: &Store) -> Result<()> {
    let id = known(store, true)?;
    let (key, other) = (store.key("test"), store.key("lint"));
    let main = token(store, id, "push", "refs/heads/main")?;
    let pr = token(store, id, "pull_request", "refs/pull/1/merge")?;
    check!(store.record(&main, &key)? == 201, "main couldn't record");
    check!(
        store.record(&pr, &other)? == 201,
        "a pull request couldn't record"
    );
    check!(
        store.record(&pr, &key)? == 201,
        "a pull request couldn't record"
    );
    let (status, passes) = store.lookup(None, &[&key, &other], Some(id))?;
    check!(
        status == 200,
        "a public repository's tokenless lookup answered {status}"
    );
    let found: Vec<(&str, &str)> = passes
        .iter()
        .map(|pass| (pass.key.as_str(), pass.scope.as_str()))
        .collect();
    check!(
        found == [(key.as_str(), "trusted")],
        "it read {found:?}, not only main's pass"
    );
    // It can never record.
    let body = json!({ "key": other, "job": "lint", "repository_id": id }).to_string();
    let (status, _) = store.post("v1/record", None, &body)?;
    check!(
        status == 401,
        "a tokenless record answered {status}, not 401"
    );
    Ok(())
}

pub fn private(store: &Store) -> Result<()> {
    let id = known(store, false)?;
    let key = store.key("test");
    let main = token(store, id, "push", "refs/heads/main")?;
    check!(store.record(&main, &key)? == 201, "main couldn't record");
    let (status, _) = store.lookup(None, &[&key], Some(id))?;
    check!(
        status == 401,
        "a private repository's tokenless lookup answered {status}, not 401"
    );
    let (status, _) = store.lookup(None, &[&key], None)?;
    check!(
        status == 401,
        "a tokenless lookup naming no repository answered {status}, not 401"
    );
    // A malformed `Authorization` header isn't "no token": it's refused.
    let open = known(store, true)?;
    let body = json!({ "keys": [key], "repository_id": open }).to_string();
    for malformed in ["Basic abc", "Bearer", "token"] {
        let (status, _) = store.post("v1/lookup", Some(malformed), &body)?;
        check!(
            status == 401,
            "`Authorization: {malformed}` answered {status}, not 401"
        );
    }
    Ok(())
}

pub fn token_wins(store: &Store) -> Result<()> {
    let (mine, theirs) = (known(store, false)?, known(store, true)?);
    let key = store.key("test");
    let other = token(store, theirs, "push", "refs/heads/main")?;
    check!(
        store.record(&other, &key)? == 201,
        "the other repository couldn't record"
    );
    let me = token(store, mine, "push", "refs/heads/main")?;
    let (status, passes) = store.lookup(Some(&me), &[&key], Some(theirs))?;
    check!(status == 200, "the lookup answered {status}, not 200");
    check!(
        passes.is_empty(),
        "a body's `repository_id` read another repository's pass"
    );
    Ok(())
}
