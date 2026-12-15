//! `toolchains` from a template or a workflow (#821). A list the job didn't write reaches jobs
//! nobody checked it against, so `cigen validate` refuses one that leaves out a toolchain the
//! job's steps run. A job's own list wins over a template's, and a template's over the
//! workflow's, and `cigen explain` says where it came from.

mod support;

use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A repository whose workflow `ci` has `workflow` (settings text) and whose job `test` has
/// `job` (config text) and runs `command`.
fn fixture(workflow: &str, templates: &str, job: &str, command: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: github\n{templates}"),
    )
    .write(".cigen/workflows/ci/config.yml", workflow)
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!(
            "image: ubuntu-latest\ninputs: \"src/**\"\n{job}steps:\n  - run:\n      \
                 name: Run tests\n      command: {command}\n"
        ),
    )
    .write("Cargo.lock", "version = 4\n")
    .write("pnpm-lock.yaml", "lockfileVersion: '9.0'\n")
    .write(
        "package.json",
        "{ \"scripts\": { \"build\": \"echo building\" } }\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo
}

/// `validate`'s errors with `code`, as (path, message, suggestion).
fn refusals(repo: &FixtureRepo, code: &str) -> Vec<(String, String, String)> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    report["errors"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|error| error["code"] == code)
        .map(|error| {
            let path: Vec<&str> = (error["path"].as_array().unwrap().iter())
                .map(|part| part.as_str().unwrap())
                .collect();
            (
                path.join("."),
                error["message"].as_str().unwrap().to_string(),
                error["suggestion"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

const RUST_TEMPLATE: &str = "templates:\n  rust:\n    toolchains: [rust]\n";

#[test]
fn a_workflow_default_that_leaves_out_a_toolchain_the_steps_run_is_refused() {
    let repo = fixture("toolchains: [rust]\n", "", "", "pnpm build");
    let found = refusals(&repo, "unlisted_toolchain");
    assert_eq!(found.len(), 1, "{found:?}");
    let (path, message, suggestion) = &found[0];
    assert_eq!(path, "workflows.ci.jobs.test.steps.0");
    assert!(message.contains("job `test`"), "{message}");
    assert!(message.contains("from workflow ci"), "{message}");
    assert!(message.contains("leaves out node"), "{message}");
    assert!(message.contains("`pnpm` in step 0"), "{message}");
    assert!(suggestion.contains("own `toolchains:`"), "{suggestion}");
}

#[test]
fn a_template_s_list_is_checked_the_same_way() {
    let repo = fixture("", RUST_TEMPLATE, "extends: rust\n", "pnpm build");
    let found = refusals(&repo, "unlisted_toolchain");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].1.contains("from template rust"), "{found:?}");
}

#[test]
fn a_job_s_own_list_wins_and_is_trusted_as_written() {
    // The job wrote its list looking at its steps: no check, and the template's is replaced.
    let repo = fixture(
        "toolchains: [rust]\n",
        RUST_TEMPLATE,
        "extends: rust\ntoolchains: [rust, node]\n",
        "pnpm build",
    );
    assert!(refusals(&repo, "unlisted_toolchain").is_empty());
    repo.generate();
    let mut sim = simulator(&repo);
    sim.provide_command("pnpm", "echo \"pnpm $*\"\n").unwrap();
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    repo.write(
        "package.json",
        "{ \"scripts\": { \"build\": \"echo built\" } }\n",
    );
    let changed = repo.commit("change a package script");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
}

#[test]
fn an_inherited_list_narrows_the_hash_and_explain_says_where_it_came_from() {
    let repo = fixture("toolchains: [rust]\n", "", "", "cargo test");
    assert!(refusals(&repo, "unlisted_toolchain").is_empty());
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("rust: added, `toolchains` from workflow ci"),
        "{text}"
    );
    assert!(text.contains("node: not added"), "{text}");

    // The template's list replaces the workflow's.
    let repo = fixture(
        "toolchains: [node]\n",
        RUST_TEMPLATE,
        "extends: rust\n",
        "cargo test",
    );
    assert!(refusals(&repo, "unlisted_toolchain").is_empty());
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("rust: added, `toolchains` from template rust"),
        "{text}"
    );
}

#[test]
fn a_workflow_s_unknown_toolchain_is_reported_at_the_workflow() {
    let repo = fixture("toolchains: [rust, cobol]\n", "", "", "cargo test");
    let found = refusals(&repo, "invalid_value");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "workflows.ci.toolchains.1");
    assert!(found[0].1.contains("workflow `ci`"), "{found:?}");
}
