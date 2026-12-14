//! Requests the store must refuse.

use super::{check, token, with_main};
use crate::client::{Claims, Store};
use anyhow::Result;
use serde_json::json;

pub fn not_a_ref(store: &Store) -> Result<()> {
    let id = with_main(store)?;
    let forged = token(store, id, "push", "trusted")?;
    let key = store.key("test");
    let status = store.record(&forged, &key)?;
    check!(
        status == 403,
        "a record with ref `trusted` answered {status}, not 403"
    );
    let (status, _) = store.lookup(Some(&forged), &[&key], None)?;
    check!(
        status == 403,
        "a lookup with ref `trusted` answered {status}, not 403"
    );
    Ok(())
}

pub fn bad_tokens(store: &Store) -> Result<()> {
    let id = with_main(store)?;
    let key = store.key("test");
    let (status, _) = store.lookup(Some("made-up"), &[&key], None)?;
    check!(status == 401, "a made-up token answered {status}, not 401");
    let wrong = store.token(&Claims {
        repository_id: id,
        owner_id: id,
        git_ref: "refs/heads/main".into(),
        event: "push".into(),
        // A well-formed sha, so only the audience is wrong.
        sha: crate::client::commit_sha("push refs/heads/main"),
        audience: "sts.amazonaws.com".into(),
    })?;
    let (status, _) = store.lookup(Some(&wrong), &[&key], None)?;
    check!(
        status == 401,
        "a token for another audience answered {status}, not 401"
    );
    check!(
        store.record(&wrong, &key)? == 401,
        "a record with another audience's token wasn't 401"
    );
    // A real token with one character of its signature changed: the middle of its last
    // `.`-separated part (a JWT's signature), or of its last third when it has no `.`.
    let main = token(store, id, "push", "refs/heads/main")?;
    let tampered = tamper(&main);
    let (status, _) = store.lookup(Some(&tampered), &[&key], None)?;
    check!(
        status == 401,
        "a token with its signature changed answered {status}, not 401"
    );
    check!(
        store.record(&tampered, &key)? == 401,
        "a record with a token whose signature changed wasn't 401"
    );
    Ok(())
}

/// `token` with one character in the middle of its signature changed.
fn tamper(token: &str) -> String {
    let start = token.rfind('.').map_or(token.len() * 2 / 3, |dot| dot + 1);
    let at = start + (token.len() - start) / 2;
    token
        .char_indices()
        .map(|(n, c)| match (n == at, c) {
            (false, c) => c,
            (true, 'A') => 'B',
            (true, _) => 'A',
        })
        .collect()
}

pub fn bad_bodies(store: &Store) -> Result<()> {
    let id = with_main(store)?;
    let main = token(store, id, "push", "refs/heads/main")?;
    let bearer = format!("Bearer {main}");
    let lookup = |body: String| {
        store
            .post("v1/lookup", Some(&bearer), &body)
            .map(|(s, _)| s)
    };
    let status = lookup("not json".into())?;
    check!(
        status == 400,
        "a lookup that isn't JSON answered {status}, not 400"
    );
    let many: Vec<String> = (0..257).map(|n| store.key(&format!("t{n}"))).collect();
    let status = lookup(json!({ "keys": many }).to_string())?;
    check!(
        status == 400,
        "a lookup of 257 keys answered {status}, not 400"
    );
    let full: Vec<String> = (0..256).map(|n| store.key(&format!("t{n}"))).collect();
    let status = lookup(json!({ "keys": full }).to_string())?;
    check!(
        status == 200,
        "a lookup of 256 keys answered {status}, not 200"
    );
    let good = store.key("test");
    let hash = good.rsplit('/').next().unwrap_or_default();
    let bad = [
        "cigen/1/0/test".to_string(),
        "not-a-cigen-key".to_string(),
        format!("cigen/one/0/test/{hash}"),
        format!("cigen/01/0/test/{hash}"),
        format!("cigen/4294967296/0/test/{hash}"),
        format!("cigen/1/0/te st/{hash}"),
        format!("cigen/1/0/test/{}", &hash[1..]),
        format!("cigen/1/0/test/{}", hash.to_uppercase()),
        format!("{good}/extra"),
    ];
    for key in &bad {
        let key = key.as_str();
        let status = lookup(json!({ "keys": [key] }).to_string())?;
        check!(
            status == 400,
            "a lookup of `{key}` answered {status}, not 400"
        );
        let status = store.record(&main, key)?;
        check!(
            status == 400,
            "a record of `{key}` answered {status}, not 400"
        );
    }
    Ok(())
}
