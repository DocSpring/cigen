//! Another job's upload in a job with a cigen `matrix:` (Mastodon's `test-search`, three
//! instances that each upload `test-search-logs` on failure). Its name takes one literal value
//! when it uses no matrix value, so it counts against that name only. Before, cigen read every
//! upload of such a job as one that may take any name, and no same-run download in the config
//! was trusted: the job that extracted one never skipped.

mod support;

use support::fixture_repo::FixtureRepo;

/// Uploads that may replace an artifact: pinned by a commit cigen can't date (Mastodon's
/// `upload-artifact@<sha> # v7`), or before v4.
const SHA_PINNED: &str = "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9";
const REPLACEABLE: &str = "actions/upload-artifact@v3";

/// A `logs` job with a cigen matrix that uploads `name` with `uses`, then `validate`'s refusal
/// of the `test` job's extraction: it needs `build`, which uploads `assets` by a pinned commit, downloads it into the
/// root, extracts it and runs a script.
fn warning(uses: &str, name: &str) -> Option<String> {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        \
             inputs: ['build/**']\n        steps:\n          - run: sh build/make.sh\n          \
             - uses: {SHA_PINNED}\n            with:\n              name: assets\n              \
             path: dist/artifacts.tar.gz\n      logs:\n        image: rust:latest\n        \
             inputs: ['other/**']\n        matrix:\n          os: [linux, mac]\n        steps:\n          \
             - run: sh other/make.sh ${{{{ matrix.os }}}}\n          - uses: {uses}\n            \
             if: failure()\n            with:\n              name: {name}\n              path: log/\n      \
             test:\n        image: rust:latest\n        inputs: ['src/**']\n        needs: [build]\n        \
             steps:\n          - uses: actions/download-artifact@v4\n            with:\n              \
             name: assets\n              path: ./\n          - run: tar xzf artifacts.tar.gz\n          \
             - run: sh tools/check.sh\n"
        ),
    )
    .write("tools/check.sh", "echo checking\n")
    .write("build/make.sh", "echo building\n")
    .write("other/make.sh", "echo other\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("project");
    never_skips(&repo)
}

/// What `validate` says refuses `test`'s extraction: an error under the default `strict_inputs`.
/// The refusal is found when the job is hashed, so `validate` reports it, not `generate`. None
/// when `validate` passes.
fn never_skips(repo: &FixtureRepo) -> Option<String> {
    let output = (support::cigen().current_dir(repo.path()))
        .arg("validate")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let refusal = stderr
        .lines()
        .find(|line| line.contains("job `test`") && line.contains("can't name"))
        .map(str::to_string);
    assert_eq!(output.status.success(), refusal.is_none(), "{output:?}");
    refusal
}

#[test]
fn a_literal_name_in_a_cigen_matrix_job_counts_against_that_name_only() {
    assert_eq!(warning(SHA_PINNED, "test-logs"), None);
    assert_eq!(warning(REPLACEABLE, "test-logs"), None);
    // Under a run-wide expression it's still one name.
    assert_eq!(warning(REPLACEABLE, "logs-${{ github.sha }}"), None);
}

/// False-skip guards: an upload that may replace the downloaded artifact, or whose name uses a
/// matrix value cigen doesn't expand, still makes the extraction a write cigen can't name.
#[test]
fn an_upload_that_may_replace_the_artifact_still_runs_the_job() {
    for (uses, name) in [
        (REPLACEABLE, "assets"),
        (REPLACEABLE, "logs-${{ matrix.os }}"),
    ] {
        let warning = warning(uses, name);
        assert!(
            warning
                .as_deref()
                .is_some_and(|text| text.contains("can't name")),
            "{uses} {name}: {warning:?}"
        );
    }
}

/// Another job's upload through a command whose name is a parameter (`<< parameters.name >>`,
/// called with `assets`): its name is put in per call, so it may be the downloaded one, and the
/// job runs, in a cigen `matrix:` job and in a plain one (#694 review).
#[test]
fn an_upload_named_by_a_command_parameter_still_runs_the_job() {
    for matrix in ["        matrix:\n          os: [linux, mac]\n", ""] {
        let config = format!(
            "provider: github\ncommands:\n  upload_named:\n    parameters:\n      name:\n        type: string\n    \
                 steps:\n      - uses: {REPLACEABLE}\n        with:\n          name: << parameters.name >>\n          \
                 path: log/\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        \
                 inputs: ['build/**']\n        steps:\n          - run: sh build/make.sh\n          \
                 - uses: {SHA_PINNED}\n            with:\n              name: assets\n              \
                 path: dist/artifacts.tar.gz\n      logs:\n        image: rust:latest\n        \
                 inputs: ['other/**']\n{matrix}        steps:\n          - run: sh other/make.sh\n          \
                 - upload_named:\n              name: assets\n      test:\n        image: rust:latest\n        \
                 inputs: ['src/**']\n        needs: [build]\n        steps:\n          \
                 - uses: actions/download-artifact@v4\n            with:\n              name: assets\n              \
                 path: ./\n          - run: tar xzf artifacts.tar.gz\n          - run: sh tools/check.sh\n"
        );
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", &config)
            .write("tools/check.sh", "echo checking\n")
            .write("build/make.sh", "echo building\n")
            .write("other/make.sh", "echo other\n")
            .write("src/lib.rs", "pub fn one() {}\n");
        repo.commit("project");
        let warning = never_skips(&repo);
        assert!(
            warning
                .as_deref()
                .is_some_and(|text| text.contains("can't name")),
            "{matrix}: {warning:?}"
        );
        // The producer's input changes what `test` extracts, so `test`'s hash changes with it.
        let before = hash(&repo);
        repo.write("other/make.sh", "echo changed\n");
        repo.commit("change the producer");
        assert_ne!(before, hash(&repo), "{matrix}");
    }
}

fn hash(repo: &FixtureRepo) -> String {
    let output = (support::cigen().current_dir(repo.path()))
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).to_string()
}
