//! The actions a composite action from another repository uses in turn (#859, STATUS known
//! problem 39): each nested ref resolves to its commit like a top-level one, and what that
//! action runs is read at its commit, recursively, so a nested tag that moves reruns the job.
//! `CIGEN_ACTION_FILES`, `CIGEN_ACTION_REFS_FILE` and `CIGEN_IMAGE_DIGESTS` stand in for the
//! servers and registries.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push};

const OUTER: &str = "0000000000000000000000000000000000000001";
const A: &str = "1111111111111111111111111111111111111111";
const B: &str = "2222222222222222222222222222222222222222";
const NODE: &str = "runs:\n  using: node20\n  main: index.js\n";

fn composite(uses: &[&str]) -> String {
    let steps: String = (uses.iter())
        .map(|uses| format!("    - uses: {uses}\n"))
        .collect();
    format!("runs:\n  using: composite\n  steps:\n{steps}")
}

/// A job using `uses`, its action files (`owner/repo@commit` → path → text) written beside it.
fn project(uses: &str, files: serde_json::Value) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"src/**\"]\n        steps:\n          - uses: {uses}\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    std::fs::write(repo.path().join(".git/files.json"), files.to_string()).unwrap();
    repo
}

/// `cigen hash --job test` with `refs` (`owner/repo@ref` → commit) and `digests`.
fn hash(repo: &FixtureRepo, refs: serde_json::Value, digests: serde_json::Value) -> String {
    let root = repo.path();
    let write = |name: &str, value: serde_json::Value| {
        let path = root.join(".git").join(name);
        std::fs::write(&path, value.to_string()).unwrap();
        format!("file://{}", path.display())
    };
    let (refs, digests) = (write("refs.json", refs), write("digests.json", digests));
    let files = format!("file://{}", root.join(".git/files.json").display());
    let output = support::cigen()
        .current_dir(root)
        .env("CIGEN_ACTION_FILES", files)
        .env("CIGEN_ACTION_REFS_FILE", refs)
        .env("CIGEN_IMAGE_DIGESTS", digests)
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn digests() -> serde_json::Value {
    serde_json::json!({ "*": format!("sha256:{}", "f".repeat(64)) })
}

/// Whether the job's hash is the same twice with `refs`.
fn stable(repo: &FixtureRepo, refs: &serde_json::Value) -> bool {
    hash(repo, refs.clone(), digests()) == hash(repo, refs.clone(), digests())
}

#[test]
fn a_nested_tag_that_moves_reruns_the_job() {
    let repo = project(
        &format!("acme/outer@{OUTER}"),
        serde_json::json!({
            format!("acme/outer@{OUTER}"): { "action.yml": composite(&["acme/inner@v1"]) },
            "*": { "action.yml": NODE },
        }),
    );
    let at = |commit: &str| serde_json::json!({ "acme/inner@v1": commit });
    assert!(stable(&repo, &at(A)));
    assert_ne!(hash(&repo, at(A), digests()), hash(&repo, at(B), digests()));
    // Two levels down, inside an action in a subdirectory of its repository.
    let repo = project(
        &format!("acme/outer/setup@{OUTER}"),
        serde_json::json!({
            format!("acme/outer@{OUTER}"): { "setup/action.yml": composite(&["acme/middle/sub@v2"]) },
            format!("acme/middle@{A}"): { "sub/action.yml": composite(&["acme/inner@v1"]) },
            "*": { "action.yml": NODE },
        }),
    );
    let at = |commit: &str| serde_json::json!({ "acme/middle@v2": A, "acme/inner@v1": commit });
    assert!(stable(&repo, &at(A)));
    assert_ne!(hash(&repo, at(A), digests()), hash(&repo, at(B), digests()));
}

#[test]
fn a_nested_action_pinned_by_commit_keeps_the_hash() {
    let repo = project(
        &format!("acme/outer@{OUTER}"),
        serde_json::json!({
            format!("acme/outer@{OUTER}"): { "action.yml": composite(&[&format!("acme/inner@{A}")]) },
            "*": { "action.yml": NODE },
        }),
    );
    // No ref is looked up: moving every tag changes nothing.
    let one = hash(&repo, serde_json::json!({ "*": A }), digests());
    assert_eq!(one, hash(&repo, serde_json::json!({ "*": B }), digests()));
}

/// A nested `docker://` image, and a nested Docker action's image, are looked up by digest.
#[test]
fn a_nested_image_that_moves_reruns_the_job() {
    for inner in [
        "docker://example/base:1".to_string(),
        format!("acme/inner@{A}"),
    ] {
        let repo = project(
            &format!("acme/outer@{OUTER}"),
            serde_json::json!({
                format!("acme/outer@{OUTER}"): { "action.yml": composite(&[&inner]) },
                format!("acme/inner@{A}"): {
                    "action.yml": "runs:\n  using: docker\n  image: docker://example/base:1\n"
                },
            }),
        );
        let moved = |c: char| {
            let digests = serde_json::json!({
                "example/base:1": format!("sha256:{}", c.to_string().repeat(64)),
                "*": format!("sha256:{}", "f".repeat(64)),
            });
            hash(&repo, serde_json::json!({}), digests)
        };
        assert_eq!(moved('a'), moved('a'), "{inner}");
        assert_ne!(moved('a'), moved('b'), "{inner}");
    }
}

/// What cigen can't tie to the action's commit makes the job run every time: a nested `./path`
/// (the runner reads it from the caller's workspace), an expression, a cycle, nesting deeper
/// than 10, a nested `action.yml` it can't fetch, and a nested ref it can't resolve.
#[test]
fn what_cigen_cant_follow_runs_the_job_every_time() {
    let outer = |uses: &str| {
        serde_json::json!({
            format!("acme/outer@{OUTER}"): { "action.yml": composite(&[uses]) },
            "*": { "action.yml": NODE },
        })
    };
    let refs = serde_json::json!({ "*": A });
    for uses in [
        "./.github/actions/setup",
        "acme/inner@${{ inputs.version }}",
    ] {
        let repo = project(&format!("acme/outer@{OUTER}"), outer(uses));
        assert!(!stable(&repo, &refs), "{uses}");
    }
    // A nested ref that can't be resolved.
    let repo = project(&format!("acme/outer@{OUTER}"), outer("acme/inner@v1"));
    assert!(!stable(&repo, &serde_json::json!({})));
    // A nested action.yml that can't be fetched: no files for its commit.
    let repo = project(
        &format!("acme/outer@{OUTER}"),
        serde_json::json!({
            format!("acme/outer@{OUTER}"): { "action.yml": composite(&["acme/inner@v1"]) },
        }),
    );
    assert!(!stable(&repo, &refs));
    // A cycle: outer@v1 uses inner@v1, which uses outer@v1.
    let repo = project(
        "acme/outer@v1",
        serde_json::json!({
            format!("acme/outer@{A}"): { "action.yml": composite(&["acme/inner@v1"]) },
            format!("acme/inner@{B}"): { "action.yml": composite(&["acme/outer@v1"]) },
        }),
    );
    assert!(!stable(
        &repo,
        &serde_json::json!({ "acme/outer@v1": A, "acme/inner@v1": B })
    ));
    // A chain of `depth` composite actions, each using the next, then a Node action.
    let chain = |depth: usize| {
        let mut files = serde_json::Map::new();
        let mut refs = serde_json::Map::new();
        for level in 0..depth {
            let commit = format!("{:040x}", level + 16);
            refs.insert(format!("acme/a{level}@v1"), commit.clone().into());
            files.insert(
                format!("acme/a{level}@{commit}"),
                serde_json::json!({ "action.yml": composite(&[&format!("acme/a{}@v1", level + 1)]) }),
            );
        }
        refs.insert(format!("acme/a{depth}@v1"), A.into());
        files.insert("*".to_string(), serde_json::json!({ "action.yml": NODE }));
        let repo = project("acme/a0@v1", serde_json::Value::Object(files));
        stable(&repo, &serde_json::Value::Object(refs))
    };
    assert!(chain(9), "nine deep is followed");
    assert!(!chain(11), "past ten deep is refused");
}

/// A nested tag that moves after the plan, before the job starts: the job may have run other
/// code than its plan hashed, so it records no pass.
#[test]
fn a_nested_tag_that_moves_after_the_plan_records_no_pass() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, value: serde_json::Value| {
        let path = dir.path().join(name);
        std::fs::write(&path, value.to_string()).unwrap();
        path
    };
    let plan = write("plan.json", serde_json::json!({ "acme/inner@v1": A }));
    let job = write("job.json", serde_json::json!({ "acme/inner@v1": B }));
    let files = write(
        "files.json",
        serde_json::json!({
            format!("acme/outer@{OUTER}"): { "action.yml": composite(&["acme/inner@v1"]) },
            "*": { "action.yml": NODE },
        }),
    );
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      test:\n        \
             image: ubuntu-latest\n        inputs: ['src/**']\n        env:\n          \
             CIGEN_ACTION_REFS_FILE: file://{}\n        steps:\n          \
             - uses: acme/outer@{OUTER}\n          - run: {{ name: Run tests, command: echo ok }}\n",
            job.display()
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    let mut sim = support::skip::simulator(&repo);
    sim.runner_env("CIGEN_ACTION_REFS_FILE", &url(&plan))
        .runner_env("CIGEN_ACTION_FILES", &url(&files))
        .stub_action("acme/outer", []);
    let sha = repo.commit("initial");
    let first = support::planner::run(&mut sim, &push(&sha));
    support::planner::green(&first);
    assert!(first.job("test").ran("Run tests"), "{first}");
    let log: String = (first.job("test").steps.iter())
        .map(|step| step.log.as_str())
        .collect();
    assert!(
        log.contains(&format!(
            "action `acme/inner@v1` moved from {A}, the commit its plan hashed, to {B}"
        )),
        "{first}"
    );
    let second = support::planner::run(&mut sim, &push(&sha));
    support::planner::green(&second);
    assert!(
        second.job("test").ran("Run tests"),
        "no pass was recorded: the job must run\n{second}"
    );
    let _ = WORKFLOW;
}

fn url(path: &Path) -> String {
    format!("file://{}", path.display())
}
