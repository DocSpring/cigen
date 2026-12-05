//! `cigen generate` warns when a job downloads artifacts from a job it needs that can skip its
//! own steps (`skip: in_job`): the skipped job uploads nothing. Under `skip: planner` the planner
//! runs every job a running job needs, so there's no warning.

mod support;

use support::fixture_repo::FixtureRepo;

const CODE: &str = "GITHUB_ARTIFACT_FROM_SKIPPING_JOB";

/// `build` uploads, `test` downloads; `middle` sits between them when `two_levels`.
fn generate_stderr(skip: &str, two_levels: bool) -> String {
    let (test_needs, middle) = if two_levels {
        (
            "middle",
            "      middle:\n        image: rust:latest\n        inputs: ['lib/**']\n        needs: [build]\n        steps:\n          - run: echo middle\n",
        )
    } else {
        ("build", "")
    };
    let config = format!(
        "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      build:\n        image: rust:latest\n        inputs: ['src/**']\n        steps:\n          - run: cargo build\n          - uses: actions/upload-artifact@v4\n            with: {{ name: bin, path: target }}\n{middle}      test:\n        image: rust:latest\n        inputs: ['tests/**']\n        needs: [{test_needs}]\n        steps:\n          - uses: actions/download-artifact@v4\n            with: {{ name: bin }}\n          - run: ./target/test\n"
    );
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config).write("src/lib.rs", "v1");
    let output = support::cigen()
        .args(["generate", "--config", "cigen.yml"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn in_the_job_a_download_from_a_job_that_can_skip_warns() {
    let stderr = generate_stderr("", false);
    assert!(stderr.contains(CODE), "{stderr}");
    assert!(
        stderr.contains("job `test` downloads artifacts")
            && stderr.contains("`build`, which it needs")
            && stderr.contains("skip: planner"),
        "{stderr}"
    );
    assert_eq!(stderr.matches(CODE).count(), 1, "{stderr}");
}

#[test]
fn a_need_two_levels_up_that_can_skip_warns_too() {
    let stderr = generate_stderr("", true);
    assert!(stderr.contains("`build`, which it needs"), "{stderr}");
    assert!(stderr.contains("`middle`, which it needs"), "{stderr}");
}

#[test]
fn under_the_planner_there_is_no_warning() {
    let stderr = generate_stderr("    skip: planner\n", false);
    assert!(!stderr.contains(CODE), "{stderr}");
}
