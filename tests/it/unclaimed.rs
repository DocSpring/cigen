//! `cigen unclaimed`: the tracked files no job's hash reads, the config's own files and the
//! `unclaimed` globs aside.

use crate::support;

use serde_json::{Value, json};
use support::fixture_repo::FixtureRepo;

const JOB: &str = ".cigen/workflows/ci/jobs/test.yml";

/// A job with a declared input, a script named in a step, a lockfile and a floating toolchain
/// pin, and files no job uses.
fn fixture(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write(
            JOB,
            "image: rust:latest\ninputs: ['src/**']\nsteps:\n  - run: sh scripts/check.sh\n",
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("Cargo.lock", "# lock\n")
        .write("rust-toolchain.toml", "[toolchain]\nchannel = \"stable\"\n")
        .write("scripts/check.sh", "echo ok\n")
        .write("scripts/release.sh", "echo release\n")
        .write("README.md", "# demo\n")
        .write("docs/guide.md", "guide\n");
    repo.commit("initial");
    repo
}

fn run(repo: &FixtureRepo, args: &[&str]) -> std::process::Output {
    support::cigen()
        .current_dir(repo.path())
        .args(args)
        // Floating toolchains aren't resolved: a dist server nobody can reach proves it.
        .env("CIGEN_RUST_DIST_URL", "http://127.0.0.1:9/unreachable")
        .output()
        .unwrap()
}

fn json(repo: &FixtureRepo, extra: &[&str]) -> Value {
    let mut args = vec!["unclaimed", "--format", "json"];
    args.extend_from_slice(extra);
    let output = run(repo, &args);
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn lists_the_tracked_files_no_jobs_hash_reads() {
    let repo = fixture("provider: github\nunclaimed: ['README.md']\n");
    // Untracked files aren't the project's.
    repo.write("scratch.txt", "not tracked\n");
    assert_eq!(
        json(&repo, &[]),
        json!({
            // `src/lib.rs` (declared), `scripts/check.sh` (named in a step), `Cargo.lock` and
            // `rust-toolchain.toml` (derived) are claimed; the two config files are the config.
            "files": ["docs/guide.md", "scripts/release.sh"],
            "tracked": 9,
            "claimed": 4,
            "config": 2,
            "ignored": 1,
            "unused_patterns": [],
        })
    );
}

#[test]
fn text_output_names_each_file_and_the_fix() {
    let repo = fixture("provider: github\n");
    let output = run(&repo, &["unclaimed"]);
    assert!(
        output.status.success(),
        "it exits 0 unless asked: {output:?}"
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        text,
        "3 of 9 tracked files are unclaimed: no job's hash reads them (4 read by a job's hash, 2 \
         in the config, 0 under `unclaimed`).\n  README.md\n  docs/guide.md\n  \
         scripts/release.sh\n\nAdd each file a job uses to its `inputs`, and list the rest under \
         `unclaimed`.\n"
    );
}

#[test]
fn check_fails_while_any_file_is_unclaimed() {
    let repo = fixture("provider: github\nunclaimed: ['README.md', 'docs/']\n");
    let output = run(&repo, &["unclaimed", "--check"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("scripts/release.sh"),
        "{output:?}"
    );

    repo.write(
        ".cigen/config.yml",
        "provider: github\nunclaimed: ['README.md', 'docs/', 'scripts/release.sh', 'stale/']\n",
    );
    repo.commit("claim the rest");
    let output = run(&repo, &["unclaimed", "--check"]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.starts_with("Every tracked file is claimed (9 files: 4 read by a job's hash, 2 in the config, 3 under `unclaimed`).\n"),
        "{text}"
    );
    assert!(
        text.contains("The `unclaimed` glob `stale/` matches no tracked file"),
        "{text}"
    );
}

#[test]
fn each_matrix_instance_claims_its_own_inputs() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      build:\n        matrix:\n          os: [linux, mac]\n        inputs: [\"src/${{ matrix.os }}/**\"]\n        steps: [{ run: make }]\n",
    )
    .write("src/linux/a", "linux\n")
    .write("src/mac/a", "mac\n")
    .write("src/windows/a", "windows\n");
    repo.commit("initial");
    let found = json(&repo, &[]);
    assert_eq!(found["files"], json!(["src/windows/a"]), "{found}");
    assert_eq!(found["claimed"], 2, "{found}");
}

#[test]
fn unclaimed_doesnt_change_a_jobs_hash() {
    let repo = fixture("provider: github\n");
    let hash = |repo: &FixtureRepo| {
        let output = run(repo, &["hash", "--job", "test"]);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let before = hash(&repo);
    repo.write(
        ".cigen/config.yml",
        "provider: github\nunclaimed: ['README.md', 'src/']\n",
    );
    assert_eq!(hash(&repo), before);
    // A file `unclaimed` names but a job reads is still claimed, and still hashed.
    assert_eq!(json(&repo, &[])["claimed"], 4);
}

#[test]
fn unclaimed_entries_must_be_globs() {
    for (entry, message) in [
        (
            "'@rust'",
            "`unclaimed` takes globs, not input groups (`@rust`)",
        ),
        ("''", "an `unclaimed` entry is empty"),
        ("'docs\\guide'", "docs\\guide"),
    ] {
        let repo = fixture(&format!("provider: github\nunclaimed: [{entry}]\n"));
        let output = run(&repo, &["validate"]);
        assert!(!output.status.success(), "{entry}: {output:?}");
        let all = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(all.contains(message), "{entry}: {all}");
        assert!(all.contains("unclaimed"), "{entry}: {all}");
    }
}
