//! `cigen explain <job>`: the inputs behind a job's hash, and the same hash `cigen hash --job`
//! prints.

mod support;

use serde_json::{Value, json};
use support::fixture_repo::FixtureRepo;

/// A job with a nested input group, a plain pattern, a script named in a step, a command, a
/// lockfile and a toolchain pin.
fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\ninput_groups:\n  rust: ['src/**/*.rs', '@manifests']\n  manifests: ['Cargo.toml']\n",
    )
    .write(
        ".cigen/commands/setup.yml",
        "steps:\n  - run: echo setting up\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: rust:latest\ninputs: ['@rust', 'tests/**']\nsteps:\n  - setup\n  - run: sh scripts/check.sh\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("src/main.rs", "fn main() {}\n")
    .write("Cargo.toml", "[package]\nname = \"demo\"\n")
    .write("Cargo.lock", "# lock\n")
    .write("rust-toolchain.toml", "[toolchain]\nchannel = \"stable\"\n")
    .write("scripts/check.sh", "echo ok\n");
    repo.commit("initial");
    repo
}

fn run(repo: &FixtureRepo, args: &[&str]) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn explain_json(repo: &FixtureRepo) -> Value {
    serde_json::from_str(&run(repo, &["explain", "test", "--format", "json"])).unwrap()
}

#[test]
fn explain_lists_declared_and_derived_inputs_with_their_files() {
    let repo = fixture();
    let explained = explain_json(&repo);
    assert_eq!(explained["job"], "test");
    assert_eq!(explained["workflow"], "ci");
    assert_eq!(
        explained["inputs"],
        json!([
            {
                "entry": "@rust",
                "patterns": [
                    { "pattern": "Cargo.toml", "files": ["Cargo.toml"] },
                    { "pattern": "src/**/*.rs", "files": ["src/lib.rs", "src/main.rs"] },
                ],
            },
            { "entry": "tests/**", "patterns": [{ "pattern": "tests/**", "files": [] }] },
        ])
    );
    assert_eq!(explained["derived"]["config"], json!(["command:setup"]));
    assert_eq!(
        explained["derived"]["files"],
        json!([
            { "path": "Cargo.lock", "reason": "lockfile" },
            { "path": "rust-toolchain.toml", "reason": "toolchain pin" },
            { "path": "scripts/check.sh", "reason": "named in a step" },
        ])
    );
}

#[test]
fn explain_prints_exactly_the_hash_that_hash_job_prints() {
    let repo = fixture();
    let hash = || run(&repo, &["hash", "--job", "test"]).trim().to_string();
    let before = hash();
    assert_eq!(explain_json(&repo)["hash"], before.as_str());
    let text = run(&repo, &["explain", "test"]);
    // A note on what CI adds may follow (cigen's skip actions, #628).
    assert!(text.contains(&format!("\nHash: {before}\n")), "{text}");

    // Change a derived input: both move together.
    repo.write("scripts/check.sh", "echo changed\n");
    let after = hash();
    assert_ne!(before, after);
    assert_eq!(explain_json(&repo)["hash"], after.as_str());
}

#[test]
fn the_text_form_reads_top_to_bottom() {
    let repo = fixture();
    let text = run(&repo, &["explain", "test"]);
    let expected_start = "\
Job `test` in workflow `ci`

Declared inputs:
  @rust
    Cargo.toml (1 file)
      Cargo.toml
    src/**/*.rs (2 files)
      src/lib.rs
      src/main.rs
  tests/** (no files)

Derived inputs:
  command:setup
  Cargo.lock (lockfile)
  rust-toolchain.toml (toolchain pin)
  scripts/check.sh (named in a step)
  **/package.json (every package.json, no files)

Also hashed:
  cigen ";
    assert!(text.starts_with(expected_start), "{text}");
}

#[test]
fn an_unknown_job_suggests_the_closest() {
    let repo = fixture();
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "tset"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(
        stderr,
        "error: there's no job named `tset`\n  help: did you mean `test`?\n\nThe config has 1 problem. `cigen validate --format json` lists them as data.\n"
    );
}

#[test]
fn module_inputs_are_listed_and_move_the_hash() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        modules: [rust]\n        inputs: ['src/**']\n        steps:\n          - run: cargo test\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("Cargo.toml", "[package]\nname = \"demo\"\n")
    .write("crates/a/Cargo.toml", "[package]\nname = \"a\"\n");
    repo.commit("initial");

    let explained = explain_json(&repo);
    let modules = explained["derived"]["patterns"].as_array().unwrap();
    let nested = modules
        .iter()
        .find(|input| input["pattern"] == "**/Cargo.toml")
        .unwrap_or_else(|| panic!("no **/Cargo.toml in {modules:?}"));
    assert_eq!(nested["reason"], "from a module");
    assert_eq!(
        nested["files"],
        json!(["Cargo.toml", "crates/a/Cargo.toml"])
    );
    let text = run(&repo, &["explain", "test"]);
    assert!(
        text.contains(
            "  **/Cargo.toml (from a module, 2 files)\n    Cargo.toml\n    crates/a/Cargo.toml\n"
        ),
        "{text}"
    );

    // A file only a module contributes moves explain's hash and hash --job's together.
    let before = explained["hash"].as_str().unwrap().to_string();
    repo.write("crates/a/Cargo.toml", "[package]\nname = \"a2\"\n");
    repo.commit("change a module input");
    let after = run(&repo, &["hash", "--job", "test"]).trim().to_string();
    assert_ne!(before, after);
    assert_eq!(explain_json(&repo)["hash"], after.as_str());
}

#[test]
fn the_jobs_a_job_needs_are_listed_with_their_hashes() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        inputs: ['build/**']\n        steps: [{ run: make }]\n      test:\n        needs: [build]\n        inputs: ['src/**']\n        steps: [{ run: make test }]\n",
    )
    .write("build/version", "1\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");

    let build = run(&repo, &["hash", "--job", "build"]).trim().to_string();
    let explained = explain_json(&repo);
    assert_eq!(
        explained["needs"],
        json!([{ "job": "build", "hash": build }])
    );
    let text = run(&repo, &["explain", "test"]);
    assert!(
        text.contains(&format!(
            "\nNeeds (each job's own hash):\n  build {build}\n"
        )),
        "{text}"
    );

    // A change to what `build` hashes moves `test`'s hash, in explain and hash --job alike.
    let before = explained["hash"].as_str().unwrap().to_string();
    repo.write("build/version", "2\n");
    repo.commit("change build");
    let after = run(&repo, &["hash", "--job", "test"]).trim().to_string();
    assert_ne!(before, after);
    assert_eq!(explain_json(&repo)["hash"], after.as_str());
}

#[test]
fn a_matrix_job_says_each_entry_is_hashed_and_shows_an_entrys_hash() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: ['src/**']\n        github:\n          strategy:\n            matrix:\n              rust: [stable, nightly]\n        steps: [{ run: make test }]\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");

    let text = run(&repo, &["explain", "test"]);
    assert!(text.contains("each entry is hashed in"), "{text}");
    assert_eq!(explain_json(&repo)["runs_matrix"], true);

    // With an entry, the hash is the one the entry's CI hash step computes.
    let entry = r#"{"rust": "nightly", "os": "ubuntu-latest"}"#;
    let ci = run(&repo, &["hash", "--job", "test", "--matrix", entry])
        .trim()
        .to_string();
    let explained: Value = serde_json::from_str(&run(
        &repo,
        &["explain", "test", "--format", "json", "--matrix", entry],
    ))
    .unwrap();
    assert_eq!(explained["hash"], ci.as_str());
    assert_ne!(explained["hash"], explain_json(&repo)["hash"]);
    assert_eq!(
        explained["matrix_entry"],
        json!({ "os": "ubuntu-latest", "rust": "nightly" })
    );
    let text = run(&repo, &["explain", "test", "--matrix", entry]);
    assert!(
        text.contains("  the matrix entry {\"os\":\"ubuntu-latest\",\"rust\":\"nightly\"}\n"),
        "{text}"
    );
    assert!(!text.contains("each entry is hashed in"), "{text}");
}

/// A job in `after` is hashed like a need, and listed as its own kind: the job consumes nothing
/// from it, so a planned run may skip it while the job runs.
#[test]
fn explain_lists_after_jobs_apart_from_needs() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         shard:\n        inputs: ['tests/**']\n        steps:\n          - run: ./t\n      \
         e2e:\n        inputs: ['e2e/**']\n        steps:\n          - run: ./e\n      \
         build:\n        needs: [e2e]\n        after: [shard]\n        inputs: ['src/**']\n        \
         steps:\n          - run: ./b\n",
    )
    .write("tests/t", "t\n")
    .write("e2e/e", "e\n")
    .write("src/b", "b\n");
    repo.commit("initial");
    let text = run(&repo, &["explain", "build"]);
    let needs = text
        .find("Needs (each job's own hash):\n  e2e ")
        .expect(&text);
    let after = text
        .find(
            "After (hashed like needs; build consumes nothing from them, so a planned run may \
             skip one while build runs):\n  shard ",
        )
        .expect(&text);
    assert!(needs < after, "{text}");
    assert!(!text[needs..after].contains("shard"), "{text}");

    let json: Value =
        serde_json::from_str(&run(&repo, &["explain", "build", "--format", "json"])).unwrap();
    let needs = json["needs"].as_array().unwrap();
    let after: Vec<_> = needs
        .iter()
        .filter(|need| need["after"] == json!(true))
        .collect();
    assert_eq!(after.len(), 1, "{json}");
    assert_eq!(after[0]["job"], "shard");
}
