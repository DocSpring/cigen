//! The S3 pass-record store (`cigen::store::S3Store`) against a fake S3 that checks signatures
//! (`crates/s3fake`): a pass is an object a write key put at the pass's key, whose body names that
//! key; every other answer is a miss or, when the store misbehaves, an error, which the planner
//! reads as "no passes", so every job runs.

use cigen::store::{
    PassKey, PassRecord, PassStore as _, Recorded, RunIdentity, S3Credentials, S3Location, S3Store,
};
use cigen_s3fake::{BUCKET, FakeS3, Mode, READ, REGION, WRITE};
use std::time::{Duration, Instant};

const HASH: &str = "9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c";
const PREFIX: &str = "ci/";

fn key(job: &str) -> PassKey {
    PassKey::new(1, 0, job, HASH).unwrap()
}

const REPOSITORY: &str = "42";

fn location(s3: &FakeS3, repository: &str) -> S3Location {
    S3Location {
        endpoint: Some(s3.endpoint()),
        bucket: BUCKET.into(),
        region: REGION.into(),
        prefix: PREFIX.into(),
        repository: repository.into(),
    }
}

fn store_of(s3: &FakeS3, repository: &str, (id, secret): (&str, &str)) -> S3Store {
    S3Store::new(&location(s3, repository), S3Credentials::new(id, secret)).unwrap()
}

fn store(s3: &FakeS3, key: (&str, &str)) -> S3Store {
    store_of(s3, REPOSITORY, key)
}

/// Where the store keeps `job`'s pass.
fn object(job: &str) -> String {
    format!("{PREFIX}{REPOSITORY}/{}", key(job))
}

fn main_push() -> RunIdentity {
    RunIdentity {
        event: "push".into(),
        git_ref: "refs/heads/main".into(),
        sha: "abc123".into(),
        run_url: "https://github.com/o/r/actions/runs/7".into(),
        run_attempt: 1,
        cigen_version: "0.0.0-test".into(),
    }
}

fn record(job: &str) -> PassRecord {
    PassRecord {
        job: job.into(),
        ..PassRecord::default()
    }
}

#[test]
fn a_pass_the_write_key_records_is_found_with_the_read_key() {
    let s3 = FakeS3::start().unwrap();
    let recorded = store(&s3, WRITE)
        .record(&main_push(), &key("test"), &record("test"))
        .unwrap();
    assert_eq!(recorded, Recorded::Yes);
    // Stored under the prefix and the repository, at the pass's key.
    let objects = s3.objects();
    assert_eq!(objects.keys().collect::<Vec<_>>(), [&object("test")]);

    let found = store(&s3, READ)
        .lookup(&main_push(), &[key("test"), key("build")])
        .unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    let pass = &found[&key("test")];
    assert_eq!(pass.scope, "trusted");
    assert_eq!(pass.sha, "abc123");
    assert_eq!(pass.git_ref, "refs/heads/main");
    assert_eq!(pass.run_url, "https://github.com/o/r/actions/runs/7");
    assert!(!pass.recorded_at.is_empty());
}

#[test]
fn the_read_key_can_never_record() {
    let s3 = FakeS3::start().unwrap();
    let error = store(&s3, READ)
        .record(&main_push(), &key("test"), &record("test"))
        .unwrap_err();
    assert!(format!("{error:#}").contains("403"), "{error:#}");
    assert_eq!(s3.refused_writes(), 1);
    assert!(s3.objects().is_empty());
}

/// An object at the right path whose body names another key, or isn't a record at all, is no
/// pass: the lookup fails, so every job runs.
#[test]
fn an_object_that_isnt_this_keys_record_fails_the_lookup() {
    let other = format!(
        r#"{{"key": "{}", "sha": "abc", "ref": "refs/heads/main"}}"#,
        key("build")
    );
    for body in [other.as_str(), "not json", "{}", r#"{"key": 7}"#] {
        let s3 = FakeS3::start().unwrap();
        s3.put(&object("test"), body.as_bytes());
        let error = store(&s3, READ)
            .lookup(&main_push(), &[key("test")])
            .unwrap_err();
        assert!(format!("{error:#}").contains("test"), "{body}: {error:#}");
    }
}

#[test]
fn a_store_that_misbehaves_fails_the_lookup_and_the_record() {
    for mode in [Mode::Down, Mode::ServerError] {
        let s3 = FakeS3::start().unwrap();
        store(&s3, WRITE)
            .record(&main_push(), &key("test"), &record("test"))
            .unwrap();
        s3.set_mode(mode);
        assert!(
            store(&s3, READ)
                .lookup(&main_push(), &[key("test")])
                .is_err(),
            "{mode:?}"
        );
        assert!(
            store(&s3, WRITE)
                .record(&main_push(), &key("build"), &record("build"))
                .is_err(),
            "{mode:?}"
        );
    }
}

#[test]
fn a_slow_store_fails_the_lookup_by_its_deadline() {
    let s3 = FakeS3::start().unwrap();
    s3.set_mode(Mode::Slow);
    let keys: Vec<PassKey> = (0..20).map(|n| key(&format!("job{n}"))).collect();
    let start = Instant::now();
    let result = store(&s3, READ)
        .with_timeouts(Duration::from_millis(300), Duration::from_secs(1))
        .lookup(&main_push(), &keys);
    assert!(result.is_err());
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
}

/// S3 answers 403 for a key that has no object when the reading key lacks `s3:ListBucket`, so a
/// 403 is a miss. When every key is refused, the key probably can't read at all (no
/// `s3:GetObject`, or a wrong secret): the lookup fails and says so.
#[test]
fn every_key_refused_fails_the_lookup_and_says_why() {
    let s3 = FakeS3::start().unwrap();
    s3.set_mode(Mode::Forbidden);
    let error = store(&s3, READ)
        .lookup(&main_push(), &[key("test"), key("build")])
        .unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("s3:GetObject"), "{error}");

    // A wrong secret is refused the same way (the signature doesn't match).
    let s3 = FakeS3::start().unwrap();
    let error = store(&s3, (READ.0, "wrong"))
        .lookup(&main_push(), &[key("test")])
        .unwrap_err();
    assert!(format!("{error:#}").contains("s3:GetObject"), "{error:#}");
}

#[test]
fn many_keys_are_looked_up_together() {
    let s3 = FakeS3::start().unwrap();
    let writer = store(&s3, WRITE);
    let keys: Vec<PassKey> = (0..40).map(|n| key(&format!("job{n}"))).collect();
    for (n, key) in keys.iter().enumerate().filter(|(n, _)| n % 2 == 0) {
        writer
            .record(&main_push(), key, &record(&format!("job{n}")))
            .unwrap();
    }
    let found = store(&s3, READ).lookup(&main_push(), &keys).unwrap();
    assert_eq!(found.len(), 20);
    assert_eq!(s3.reads(), 40);
}

#[test]
fn an_error_never_shows_the_signed_url() {
    let s3 = FakeS3::start().unwrap();
    s3.set_mode(Mode::ServerError);
    let error = store(&s3, READ)
        .lookup(&main_push(), &[key("test")])
        .unwrap_err();
    let error = format!("{error:#}");
    assert!(!error.contains("X-Amz-Signature"), "{error}");
    assert!(!error.contains(READ.0), "{error}");
}

#[test]
fn the_endpoint_must_be_https_or_this_machine() {
    let credentials = || S3Credentials::new(READ.0, READ.1);
    let at = |endpoint: Option<&str>| S3Location {
        endpoint: endpoint.map(str::to_string),
        bucket: BUCKET.into(),
        region: "auto".into(),
        prefix: String::new(),
        repository: REPOSITORY.into(),
    };
    for good in [
        None,
        Some("https://account.r2.cloudflarestorage.com"),
        Some("http://127.0.0.1:9000"),
        Some("http://localhost:9000"),
    ] {
        assert!(S3Store::new(&at(good), credentials()).is_ok(), "{good:?}");
    }
    for bad in [
        "http://s3.example.com",
        "https://user@s3.example.com",
        "http://localhost@evil.example",
        "ftp://s3.example.com",
        "not a url",
    ] {
        assert!(
            S3Store::new(&at(Some(bad)), credentials()).is_err(),
            "{bad}"
        );
    }
}

/// Against a real bucket, when `CIGEN_S3_TEST_ENDPOINT` (empty for AWS), `CIGEN_S3_TEST_BUCKET`,
/// `CIGEN_S3_TEST_REGION` and a key that can write (`AWS_ACCESS_KEY_ID`,
/// `AWS_SECRET_ACCESS_KEY`) are set: `cargo test --test it s3_store:: -- --ignored`. It writes one
/// object under `cigen-test/`.
#[test]
#[ignore = "needs a real bucket"]
fn a_real_bucket_records_and_finds_a_pass() {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let endpoint = var("CIGEN_S3_TEST_ENDPOINT");
    let location = S3Location {
        endpoint: (!endpoint.is_empty()).then_some(endpoint),
        bucket: var("CIGEN_S3_TEST_BUCKET"),
        region: var("CIGEN_S3_TEST_REGION"),
        prefix: "cigen-test/".into(),
        repository: "0".into(),
    };
    let store = S3Store::new(
        &location,
        S3Credentials::new(&var("AWS_ACCESS_KEY_ID"), &var("AWS_SECRET_ACCESS_KEY")),
    )
    .unwrap();
    let job = format!("wire{}", std::process::id());
    store
        .record(&main_push(), &key(&job), &record(&job))
        .unwrap();
    let found = store
        .lookup(&main_push(), &[key(&job), key("never-recorded")])
        .unwrap();
    assert_eq!(found.keys().collect::<Vec<_>>(), [&key(&job)]);
}

/// Repositories sharing a bucket and prefix keep their passes apart: one never finds another's.
#[test]
fn a_repository_never_finds_another_repositorys_pass() {
    let s3 = FakeS3::start().unwrap();
    store_of(&s3, "1", WRITE)
        .record(&main_push(), &key("test"), &record("test"))
        .unwrap();
    let theirs = store_of(&s3, "2", READ)
        .lookup(&main_push(), &[key("test")])
        .unwrap();
    assert!(theirs.is_empty(), "{theirs:?}");
    let ours = store_of(&s3, "1", READ)
        .lookup(&main_push(), &[key("test")])
        .unwrap();
    assert_eq!(ours.len(), 1);
}

#[test]
fn a_repository_must_name_a_folder() {
    for bad in ["", "a/b", "..", "o'brien"] {
        let mut at = location(&FakeS3::start().unwrap(), bad);
        at.endpoint = Some("https://s3.example.com".into());
        assert!(
            S3Store::new(&at, S3Credentials::new(READ.0, READ.1)).is_err(),
            "{bad:?}"
        );
    }
}
