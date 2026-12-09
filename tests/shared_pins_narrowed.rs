//! #555: a job that lists `toolchains` hashes only the part of `mise.toml`, `.mise.toml` and
//! `.tool-versions` its tools use. A Rust job reran when `mise.toml` pinned a newer shellcheck;
//! now it reruns when the Rust pin, a tool its steps run, or anything but `[tools]` changes.

mod support;

use support::fixture_repo::FixtureRepo;

const MISE: &str =
    "[tools]\nrust = \"1.80\"\nshellcheck = \"0.10\"\n\n[env]\nRUSTFLAGS = \"-D warnings\"\n";
const TOOL_VERSIONS: &str = "rust 1.80.0\nshellcheck 0.10.0\n";

fn project(toolchains: &str, run: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n\
             {toolchains}        inputs: ['src/**']\n        steps:\n          - run: {run}\n"
        ),
    )
    .write("src/lib.rs", "pub fn f() {}\n")
    .write("tools/check.sh", "echo checking\n")
    .write("mise.toml", MISE)
    .write(".tool-versions", TOOL_VERSIONS);
    repo.commit("initial");
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "build"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Whether editing `path` from `from` to `to` moves the job's hash.
fn moves(repo: &FixtureRepo, path: &str, from: &str, to: &str) -> bool {
    let before = hash(repo);
    let original = std::fs::read_to_string(repo.path().join(path)).unwrap();
    repo.write(path, &original.replace(from, to));
    repo.commit("edit");
    let after = hash(repo);
    repo.write(path, &original);
    repo.commit("back");
    assert_eq!(hash(repo), before, "the hash is stable");
    before != after
}

const RUST: &str = "        toolchains: [rust]\n";

#[test]
fn a_narrowed_job_ignores_another_tools_pin() {
    let repo = project(RUST, "cargo test");
    assert!(!moves(&repo, "mise.toml", "0.10", "0.11"));
    assert!(!moves(
        &repo,
        ".tool-versions",
        "shellcheck 0.10.0",
        "shellcheck 0.11.0"
    ));
}

#[test]
fn a_narrowed_job_reruns_on_its_own_pins_and_the_rest_of_the_file() {
    let repo = project(RUST, "cargo test");
    assert!(moves(&repo, "mise.toml", "1.80", "1.81"));
    assert!(moves(&repo, "mise.toml", "-D warnings", "-D clippy::all"));
    assert!(moves(&repo, ".tool-versions", "rust 1.80.0", "rust 1.81.0"));
    // A tool added for its toolchain counts from then on.
    assert!(moves(
        &repo,
        "mise.toml",
        "[env]",
        "\"cargo:cargo-nextest\" = \"0.9\"\n\n[env]"
    ));
    // Not TOML any more: the whole file counts.
    assert!(moves(&repo, "mise.toml", "[tools]", "[tools"));
}

#[test]
fn a_tool_the_steps_run_counts_in_a_narrowed_job() {
    let repo = project(RUST, "cargo test && shellcheck tools/check.sh");
    assert!(moves(&repo, "mise.toml", "0.10", "0.11"));
    assert!(moves(
        &repo,
        ".tool-versions",
        "shellcheck 0.10.0",
        "shellcheck 0.11.0"
    ));
}

#[test]
fn a_job_without_toolchains_hashes_the_whole_file() {
    let repo = project("", "cargo test");
    assert!(moves(&repo, "mise.toml", "0.10", "0.11"));
    assert!(moves(
        &repo,
        ".tool-versions",
        "shellcheck 0.10.0",
        "shellcheck 0.11.0"
    ));
}
