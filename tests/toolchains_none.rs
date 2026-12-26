//! `toolchains: none`: a job that uses no toolchain hashes no root lockfile or pin. It fails
//! closed: `cigen validate` refuses it when a step (or a command's, or a module) runs a toolchain
//! whose pin the job's `inputs` don't list, and a toolchain found only in a script the step runs
//! is still hashed. Listing the pin is how a job says it uses the pin but not the lockfiles.

mod support;

use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;

/// A repository with Rust's and Node's lockfiles and pins, whose job `test` has `job` (config
/// text, indented for the job) and runs `command`.
fn fixture(templates: &str, job: &str, command: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\n{templates}workflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n{job}        steps:\n          - run: '{command}'\n"
        ),
    )
    .write("Cargo.lock", "version = 4\n")
    .write("rust-toolchain.toml", "[toolchain]\nchannel = \"1.90.0\"\n")
    .write("yarn.lock", "# yarn\n")
    .write(".nvmrc", "22\n")
    .write("tools/build.sh", "cargo build\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    repo
}

const NONE: &str = "        toolchains: none\n        inputs: ['src/**']\n";
const NONE_WITH_PIN: &str =
    "        toolchains: none\n        inputs: ['src/**', /rust-toolchain.toml]\n";

/// `validate`'s errors, as (code, message, suggestion).
fn errors(repo: &FixtureRepo) -> Vec<(String, String, String)> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (report["errors"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter())
    .map(|error| {
        (
            error["code"].as_str().unwrap_or_default().to_string(),
            error["message"].as_str().unwrap_or_default().to_string(),
            error["suggestion"].as_str().unwrap_or_default().to_string(),
        )
    })
    .collect()
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .args(["hash", "--job", "test"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Whether changing `path` moves the job's hash.
fn moves(repo: &FixtureRepo, path: &str) -> bool {
    let before = hash(repo);
    let text = std::fs::read_to_string(repo.path().join(path)).unwrap();
    repo.write(path, &format!("{text}# changed\n"));
    repo.commit(&format!("change {path}"));
    hash(repo) != before
}

#[test]
fn a_job_that_runs_no_toolchain_hashes_no_lockfile_or_pin() {
    for path in ["Cargo.lock", "rust-toolchain.toml", "yarn.lock", ".nvmrc"] {
        let repo = fixture("", NONE, "echo checked");
        assert_eq!(errors(&repo), vec![], "{path}");
        assert!(!moves(&repo, path), "{path} moved the hash");
    }
    let repo = fixture("", NONE, "echo checked");
    assert!(moves(&repo, "src/lib.rs"), "an input still moves it");
}

#[test]
fn none_with_a_toolchain_the_steps_run_is_refused() {
    let repo = fixture("", NONE, "rustup show && echo done");
    let found = errors(&repo);
    assert_eq!(found.len(), 1, "{found:?}");
    let (code, message, suggestion) = &found[0];
    assert_eq!(code, "unlisted_toolchain");
    assert!(message.contains("`toolchains: none`"), "{message}");
    assert!(
        message.contains("`rustup`") && message.contains("rust"),
        "{message}"
    );
    assert!(
        suggestion.contains("`/rust-toolchain.toml`"),
        "{suggestion}"
    );
    // Each family's word, and a module.
    for (job, command, family) in [
        (NONE, "pnpm lint", "node"),
        (NONE, "cargo fmt --check", "rust"),
        (
            "        toolchains: none\n        inputs: ['src/**']\n        modules: [rust]\n",
            "echo hi",
            "rust",
        ),
    ] {
        let found = errors(&fixture("", job, command));
        assert!(
            found
                .iter()
                .any(|(code, message, _)| code == "unlisted_toolchain"
                    && message.contains(&format!("runs {family}"))),
            "{command}: {found:?}"
        );
    }
}

#[test]
fn none_with_the_pin_listed_hashes_the_pin_but_not_the_lockfile() {
    let repo = fixture("", NONE_WITH_PIN, "rustup show && echo done");
    assert_eq!(errors(&repo), vec![]);
    assert!(moves(&repo, "rust-toolchain.toml"), "the pin moves it");
    assert!(!moves(&repo, "Cargo.lock"), "the lockfile doesn't");
    assert!(!moves(&repo, "yarn.lock"), "another toolchain's doesn't");
    // A pin an exclude of the job's `inputs` matches isn't listed: it's not hashed.
    let excluded = "        toolchains: none\n        inputs: { include: ['src/**', /rust-toolchain.toml], exclude: ['*.toml'] }\n";
    let found = errors(&fixture("", excluded, "rustup show"));
    assert!(
        found
            .iter()
            .any(|(code, _, _)| code == "unlisted_toolchain"),
        "{found:?}"
    );
    // Only the pin named by its path counts: a glob that matches it doesn't.
    let glob = "        toolchains: none\n        inputs: ['src/**', '*.toml']\n";
    let found = errors(&fixture("", glob, "rustup show"));
    assert!(
        found
            .iter()
            .any(|(code, _, _)| code == "unlisted_toolchain"),
        "{found:?}"
    );
}

#[test]
fn a_toolchain_only_a_script_runs_is_still_hashed() {
    // validate reads the step, which names no toolchain; the hash reads the script it runs,
    // which runs cargo, so Rust's lockfile stays in the hash rather than being dropped.
    let repo = fixture("", NONE, "sh tools/build.sh");
    assert_eq!(errors(&repo), vec![]);
    assert!(
        moves(&repo, "Cargo.lock"),
        "the script's toolchain is hashed"
    );
    assert!(!moves(&repo, "yarn.lock"));
}

#[test]
fn none_from_a_template_is_checked_the_same_way() {
    let templates = "templates:\n  plain:\n    toolchains: none\n";
    let job = "        extends: plain\n        inputs: ['src/**']\n";
    let found = errors(&fixture(templates, job, "cargo test"));
    assert!(
        found
            .iter()
            .any(|(code, message, _)| code == "unlisted_toolchain"
                && message.contains("`toolchains: none`")),
        "{found:?}"
    );
    let repo = fixture(templates, job, "echo checked");
    assert_eq!(errors(&repo), vec![]);
    assert!(!moves(&repo, "Cargo.lock"));
}

#[test]
fn an_empty_list_or_a_bare_word_is_refused() {
    for (toolchains, says) in [
        ("[]", "toolchains: none"),
        ("[none]", "on its own"),
        ("[rust, none]", "on its own"),
        ("rust", "`toolchains: [rust]`"),
    ] {
        let job = format!("        toolchains: {toolchains}\n        inputs: ['src/**']\n");
        let output = support::cigen()
            .current_dir(fixture("", &job, "echo hi").path())
            .args(["validate"])
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!output.status.success(), "{toolchains}: {text}");
        assert!(text.contains(says), "{toolchains}: {text}");
    }
}

#[test]
fn none_from_a_workflow_is_checked_the_same_way() {
    let workflow = |command: &str| {
        let repo = fixture("", "        inputs: ['src/**']\n", command);
        let config = std::fs::read_to_string(repo.path().join("cigen.yml")).unwrap();
        repo.write(
            "cigen.yml",
            &config.replace(
                "  ci:\n    jobs:\n",
                "  ci:\n    toolchains: none\n    jobs:\n",
            ),
        );
        repo.commit("workflow none");
        repo
    };
    let found = errors(&workflow("cargo test"));
    assert!(
        found
            .iter()
            .any(|(code, message, _)| code == "unlisted_toolchain"
                && message.contains("`toolchains: none`")),
        "{found:?}"
    );
    let repo = workflow("echo checked");
    assert_eq!(errors(&repo), vec![]);
    assert!(!moves(&repo, "Cargo.lock"));
}
