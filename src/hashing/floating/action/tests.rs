use super::super::{ReplayChannels, Source};
use super::*;
use std::rc::Rc;

const A: &str = "1111111111111111111111111111111111111111";
const B: &str = "2222222222222222222222222222222222222222";

fn as_of(channels: ReplayChannels) -> Source {
    Source::AsOf {
        date: "2025-01-01".to_string(),
        channels: Rc::new(channels),
    }
}

#[test]
fn keys_name_the_repository_and_ref() {
    assert_eq!(
        key("actions/setup-node@v4").as_deref(),
        Some("actions/setup-node@v4")
    );
    // A path inside the repository resolves with the repository.
    assert_eq!(
        key("github/codeql-action/init@main").as_deref(),
        Some("github/codeql-action@main")
    );
    // A short SHA is a ref name to the server: it matches nothing, so the job runs.
    assert_eq!(
        key("actions/checkout@1111111").as_deref(),
        Some("actions/checkout@1111111")
    );
    assert_eq!(key(&format!("actions/checkout@{A}")), None);
    assert_eq!(key("actions/checkout"), None);
    assert_eq!(key("checkout@v4"), None);
    assert!(is_commit(A) && is_commit(&A.to_uppercase()));
    assert!(!is_commit(&A[1..]) && !is_commit(&format!("{}g", &A[1..])));
}

/// A full commit is exact: it resolves to itself with no request, from every source.
#[test]
fn a_full_commit_makes_no_request() {
    let sent = requests();
    let key = format!("actions/checkout@{A}");
    for source in [Source::Live, as_of(ReplayChannels::default())] {
        let resolution = resolve(&key, &source);
        assert_eq!(resolution.value, A);
        assert_eq!(
            resolution.described,
            format!("action `{key}`, pinned to a commit")
        );
    }
    assert_eq!(requests(), sent);
}

/// A planned job hashes the commit its plan resolved, without asking a server, and reports it
/// for the plan's hand-off.
#[test]
fn a_planned_ref_hashes_the_plans_commit() {
    take_resolved_action_refs();
    let sent = requests();
    let planned = BTreeMap::from([("actions/setup-node@v4".to_string(), A.to_string())]);
    let resolution =
        with_planned_action_refs(planned, || resolve("actions/setup-node@v4", &Source::Live));
    assert_eq!(resolution.value, A);
    assert_eq!(requests(), sent);
    assert_eq!(
        take_resolved_action_refs(),
        BTreeMap::from([("actions/setup-node@v4".to_string(), A.to_string())])
    );
    assert!(take_resolved_action_refs().is_empty());
}

/// Replay can't know where a ref pointed: each hash is used once, never a constant, unless
/// tags are assumed fixed.
#[test]
fn replay_hashes_an_unresolved_ref_once() {
    let source = as_of(ReplayChannels::default());
    let first = resolve("actions/setup-node@v4", &source);
    let second = resolve("actions/setup-node@v4", &source);
    assert!(first.value.starts_with("unresolved "), "{first:?}");
    assert_ne!(first.value, second.value);
    let fixed = as_of(ReplayChannels::assuming_fixed_images());
    assert_eq!(
        resolve("actions/setup-node@v4", &fixed).value,
        resolve("actions/setup-node@v4", &fixed).value
    );
}

#[test]
fn the_stand_in_names_each_refs_commit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("refs.json");
    std::fs::write(&path, format!(r#"{{"a/b@v1": "{A}", "*": "{B}"}}"#)).unwrap();
    let url = format!("file://{}", path.display());
    assert_eq!(from_stand_in(&url, "a/b@v1").unwrap(), A);
    assert_eq!(from_stand_in(&url, "c/d@v2").unwrap(), B);
    std::fs::write(&path, format!(r#"{{"a/b@v1": "{A}"}}"#)).unwrap();
    assert!(from_stand_in(&url, "c/d@v2").is_err());
    assert!(from_stand_in(path.to_str().unwrap(), "a/b@v1").is_err());
}
