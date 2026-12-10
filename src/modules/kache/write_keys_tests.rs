//! `remote.write_access_key_secret` and `remote.write_secret_key_secret`: write keys stored under
//! names of their own in `write_environment`, beside read-only keys in the repository's secrets.
use super::*;
use crate::modules::Context;
use crate::schema::Step;
use serde_yaml::Value;
use std::path::Path;

const WRITE_KEYS: &str = "{ remote: { bucket: build-cache, access_key_secret: KACHE_RO_ACCESS_KEY_ID, secret_key_secret: KACHE_RO_SECRET_ACCESS_KEY, write_access_key_secret: KACHE_RW_ACCESS_KEY_ID, write_secret_key_secret: KACHE_RW_SECRET_ACCESS_KEY } }";
const WRITER: &str = "github.ref == format('refs/heads/{0}', github.event.repository.default_branch) && github.event_name == 'push'";

fn kache(params: &str) -> Result<Box<dyn Module>> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    load(&params, &Context::project(Path::new(".")))
}

fn with(expansion: &Expansion) -> &std::collections::BTreeMap<String, Value> {
    expansion
        .before
        .iter()
        .find_map(|step| match step {
            Step::Uses(uses) if uses.name.as_deref() == Some("Set up kache") => Some(&uses.with),
            _ => None,
        })
        .expect("the kache action")
}

/// Each key is one expression: the write secret, which only a job naming `kache-write` has (a
/// push to `save_branch`), else the read secret. Never text around two expressions.
#[test]
fn each_key_is_one_expression_preferring_the_write_environments_secret() {
    let expansion = kache(WRITE_KEYS).unwrap().expand("github").unwrap();
    let with = with(&expansion);
    assert_eq!(
        with["s3-access-key-id"],
        Value::from("${{ secrets.KACHE_RW_ACCESS_KEY_ID || secrets.KACHE_RO_ACCESS_KEY_ID }}")
    );
    assert_eq!(
        with["s3-secret-access-key"],
        Value::from(
            "${{ secrets.KACHE_RW_SECRET_ACCESS_KEY || secrets.KACHE_RO_SECRET_ACCESS_KEY }}"
        )
    );
    assert_eq!(
        expansion.github_job["environment"]["name"],
        Value::from(format!("${{{{ {WRITER} && 'kache-write' || '' }}}}"))
    );
}

#[test]
fn write_key_names_are_checked() {
    for (params, says) in [
        (
            "{ remote: { bucket: b, write_access_key_secret: RW_ID } }",
            "set both or neither",
        ),
        (
            "{ remote: { bucket: b, write_secret_key_secret: RW_KEY } }",
            "set both or neither",
        ),
        (
            "{ remote: { bucket: b, write_access_key_secret: KACHE_S3_ACCESS_KEY, write_secret_key_secret: RW_KEY } }",
            "`remote.write_access_key_secret: KACHE_S3_ACCESS_KEY` is `remote.access_key_secret` too",
        ),
        (
            "{ remote: { bucket: b, secret_key_secret: SAME, write_access_key_secret: RW_ID, write_secret_key_secret: SAME } }",
            "`remote.write_secret_key_secret: SAME` is `remote.secret_key_secret` too",
        ),
        (
            "{ remote: { bucket: b, write_access_key_secret: RW_ID, write_secret_key_secret: RW_KEY }, write_environment: null }",
            "so they need one",
        ),
        (
            "{ remote: { bucket: b, write_access_key_secret: 'RW ID', write_secret_key_secret: RW_KEY } }",
            "`remote.write_access_key_secret: RW ID` isn't a secret's name",
        ),
        (
            "{ remote: { bucket: b, write_access_key_secret: RW_ID, write_secret_key_secret: GITHUB_KEY } }",
            "`remote.write_secret_key_secret: GITHUB_KEY` isn't a secret's name",
        ),
    ] {
        let error = format!(
            "{:#}",
            kache(params).err().unwrap_or_else(|| panic!("{params}"))
        );
        assert!(error.contains(says), "{params}: {error}");
    }
}

/// CircleCI's keys are the job's `KACHE_S3_*` variables on every branch, so there's no write
/// environment for the names to point into: refused, not ignored.
#[test]
fn circleci_refuses_write_key_names() {
    let error = format!(
        "{:#}",
        kache(WRITE_KEYS).unwrap().expand("circleci").err().unwrap()
    );
    let names = "{ remote: { bucket: b, write_access_key_secret: RW_ID, write_secret_key_secret: RW_KEY } }";
    let only_write = format!(
        "{:#}",
        kache(names).unwrap().expand("circleci").err().unwrap()
    );
    for error in [error, only_write.clone()] {
        assert!(error.contains("for GitHub Actions only"), "{error}");
    }
    assert!(
        only_write.contains("`remote.write_access_key_secret`"),
        "{only_write}"
    );
}

/// The write names are in the hash, each change reruns the job, and a remote without them hashes
/// as before.
#[test]
fn the_hash_covers_the_write_key_names() {
    let base = kache(WRITE_KEYS).unwrap().resolved();
    for other in [
        WRITE_KEYS.replace("KACHE_RW_ACCESS_KEY_ID", "CACHE_WRITER_ID"),
        WRITE_KEYS.replace("KACHE_RW_SECRET_ACCESS_KEY", "CACHE_WRITER_KEY"),
    ] {
        assert_ne!(kache(&other).unwrap().resolved(), base, "{other}");
    }
    let without = kache("{ remote: { bucket: b } }").unwrap().resolved();
    assert!(
        without["remote"].get("write_access_key_secret").is_none(),
        "{without}"
    );
}
