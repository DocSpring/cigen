use super::apply;
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};

const TEST: &str = r#"
jobs:
  test:
    steps:
      - attach_workspace: { at: /tmp/cigen/workspace }
      - restore_cache:
          name: Restore build's outputs
          keys:
            - "cigen-outputs-v1-build-unplanned-branch:{{ .Branch }}:"
            - "cigen-outputs-v1-build-unplanned-branch:main:"
      - run:
          name: Unpack build's outputs
          environment: { CIGEN_SKIPPED: "" }
          command: unpack
"#;

fn planned(leaving: &[&str], hashes: &[(&str, &str)]) -> anyhow::Result<Value> {
    let mut root: Value = serde_yaml::from_str(TEST).unwrap();
    let edges = [(("test".to_string(), "build".to_string()), "--restores")].into();
    let leaving: BTreeSet<String> = leaving.iter().map(|name| name.to_string()).collect();
    let hashes: BTreeMap<String, Vec<u8>> = hashes
        .iter()
        .map(|(job, hash)| (job.to_string(), hash.as_bytes().to_vec()))
        .collect();
    apply(&mut root, &edges, &leaving, &hashes)?;
    Ok(root)
}

fn step<'a>(root: &'a Value, kind: &str) -> Option<&'a Value> {
    root["jobs"]["test"]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .find_map(|step| step.get(kind))
}

#[test]
fn a_skipped_need_is_restored_by_its_hash_and_never_attached() {
    let root = planned(&["build"], &[("build", "abc\n")]).unwrap();
    let sum = cigen::outputs::circleci::checksum(b"abc\n");
    let keys: Vec<&str> = step(&root, "restore_cache").unwrap()["keys"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|key| key.as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            format!("cigen-outputs-v1-build-{sum}-branch:{{{{ .Branch }}}}:"),
            format!("cigen-outputs-v1-build-{sum}-branch:main:"),
        ]
    );
    let env = &step(&root, "run").unwrap()["environment"];
    assert_eq!(env["CIGEN_SKIPPED"], "1");
    assert_eq!(env["CIGEN_HASH"], "abc");
    assert!(step(&root, "attach_workspace").is_none());
}

#[test]
fn a_need_that_runs_is_attached_and_never_restored() {
    let root = planned(&[], &[("build", "abc\n")]).unwrap();
    assert!(step(&root, "restore_cache").is_none());
    assert!(step(&root, "attach_workspace").is_some());
    assert_eq!(
        step(&root, "run").unwrap()["environment"]["CIGEN_SKIPPED"],
        ""
    );
}

#[test]
fn a_skipped_need_without_a_hash_fails_the_plan() {
    let error = planned(&["build"], &[]).unwrap_err();
    assert!(
        error.to_string().contains("there's no hash for `build`"),
        "{error}"
    );
}

/// The key ends the checksum with `-branch:`, so one hash's entry is never found by another's.
#[test]
fn one_hash_s_key_is_never_a_prefix_of_another_s() {
    let key = |hash: &str| {
        let root = planned(&["build"], &[("build", hash)]).unwrap();
        step(&root, "restore_cache").unwrap()["keys"][1]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (short, long) = (key("abc"), key("abcd"));
    assert!(!long.starts_with(&short) && !short.starts_with(&long));
}
