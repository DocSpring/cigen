//! A cigen `matrix:` job gives the `node` module each instance's own Node version
//! (`version: '${{ matrix.node }}'`), and each instance's hash resolves that version against
//! Node's release index (#115): a new 22.x release reruns the `22` instance and leaves the `20`
//! instance alone. The index is a `file://` directory here (`CIGEN_NODE_DIST_URL`).

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        matrix:
          node: ['20', '22']
        inputs: ['src/**']
        modules:
          - node: { install: false, cache: false, package_manager: npm, version: '${{ matrix.node }}' }
        steps:
          - run: node --test
";

fn project() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG)
        .write("package.json", "{ \"name\": \"demo\" }\n")
        .write("src/index.js", "v1");
    repo.commit("c1");
    repo
}

fn publish(dist: &Path, versions: &[&str]) {
    let entries: Vec<serde_json::Value> = versions
        .iter()
        .map(|version| serde_json::json!({ "version": version, "date": "2024-12-02", "files": ["linux-x64"], "lts": false }))
        .collect();
    std::fs::write(
        dist.join("index.json"),
        serde_json::to_string(&entries).unwrap(),
    )
    .unwrap();
}

fn hash(repo: &Path, dist: &Path, node: &str) -> String {
    let output = support::cigen()
        .args(["hash", "--job", "test", "--matrix"])
        .arg(format!("{{\"node\":\"{node}\"}}"))
        .current_dir(repo)
        .env("CIGEN_NODE_DIST_URL", format!("file://{}", dist.display()))
        .output()
        .expect("run cigen hash");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(!stderr.contains("warning"), "{stderr}");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn each_instance_resolves_its_own_version() {
    let repo = project();
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), &["v22.11.0", "v20.18.0"]);
    let (old_20, old_22) = (
        hash(repo.path(), dist.path(), "20"),
        hash(repo.path(), dist.path(), "22"),
    );
    assert_ne!(old_20, old_22);
    publish(dist.path(), &["v22.12.0", "v22.11.0", "v20.18.0"]);
    assert_eq!(
        hash(repo.path(), dist.path(), "20"),
        old_20,
        "a 22.x release reran the 20 instance"
    );
    assert_ne!(
        hash(repo.path(), dist.path(), "22"),
        old_22,
        "a 22.x release didn't rerun the 22 instance"
    );
}

/// Each instance's setup-node installs the release its own hash step resolved, falling back to
/// its own version as written.
#[test]
fn each_instance_installs_the_release_its_hash_names() {
    let repo = project();
    support::cigen()
        .args(["generate", "--config", "cigen.yml"])
        .current_dir(repo.path())
        .assert()
        .success();
    let workflow: serde_yaml::Value = serde_yaml::from_str(
        &std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap(),
    )
    .unwrap();
    for node in ["20", "22"] {
        let steps = workflow["jobs"][format!("test-{node}")]["steps"]
            .as_sequence()
            .unwrap();
        let setup = steps
            .iter()
            .find(|step| {
                step["uses"]
                    .as_str()
                    .is_some_and(|uses| uses.starts_with("actions/setup-node@"))
            })
            .expect("a setup-node step");
        let version = setup["with"]["node-version"].as_str().unwrap();
        assert!(
            // The hash step's outputs, as cigen's skip-start action passes them on (#628).
            version.starts_with("${{ fromJSON(steps.cigen.outputs.hash-outputs).node_release_")
                && version.ends_with(&format!("|| '{node}' }}}}")),
            "{version}"
        );
    }
}

/// A GitHub `strategy` matrix value is unknown until the job runs, so cigen can't resolve it, and
/// hashing its text alone would skip on another release: generation refuses it.
#[test]
fn a_github_strategy_value_is_refused() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &CONFIG
            .replace(
                "        matrix:\n          node: ['20', '22']\n",
                "        github:\n          strategy:\n            matrix:\n              node: ['20', '22']\n",
            ),
    )
    .write("package.json", "{ \"name\": \"demo\" }\n")
    .write("src/index.js", "v1");
    let error = repo.try_generate().unwrap_err();
    assert!(
        error.contains("Node `${{ matrix.node }}` isn't a version cigen can resolve"),
        "{error}"
    );
}
