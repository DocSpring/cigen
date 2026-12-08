//! `cigen generate` warns when a job downloads artifacts from a job it needs that can skip its
//! own steps (`skip: in_job`): the skipped job uploads nothing. Under `skip: planner` the planner
//! runs every job a running job needs, so there's no warning, unless the planner leaves that job
//! out and it checks its own pass in the job.

mod support;

use support::fixture_repo::FixtureRepo;

const CODE: &str = "GITHUB_ARTIFACT_FROM_SKIPPING_JOB";

/// `build` uploads, `test` downloads; `middle` sits between them when `two_levels`.
fn generate_stderr(skip: &str, two_levels: bool) -> String {
    stderr_of(&config(skip, two_levels))
}

fn config(skip: &str, two_levels: bool) -> String {
    let (test_needs, middle) = if two_levels {
        (
            "middle",
            "      middle:\n        image: rust:latest\n        inputs: ['lib/**']\n        needs: [build]\n        steps:\n          - run: echo middle\n",
        )
    } else {
        ("build", "")
    };
    format!(
        "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      build:\n        image: rust:latest\n        inputs: ['src/**']\n        steps:\n          - run: cargo build\n          - uses: actions/upload-artifact@v4\n            with: {{ name: bin, path: target }}\n{middle}      test:\n        image: rust:latest\n        inputs: ['tests/**']\n        needs: [{test_needs}]\n        steps:\n          - uses: actions/download-artifact@v4\n            with: {{ name: bin }}\n          - run: ./target/test\n"
    )
}

fn stderr_of(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config).write("src/lib.rs", "v1");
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

#[test]
fn under_the_planner_a_need_it_leaves_out_warns() {
    // Each of these keeps the planner from planning `build`, which then checks its own pass.
    for extra in [
        "        github:\n          strategy:\n            matrix: ${{ fromJSON(vars.RUSTS) }}\n",
        "        github:\n          runs-on: windows-latest\n",
        "        github:\n          if: always()\n",
    ] {
        let config = config("    skip: planner\n", false).replace(
            "inputs: ['src/**']\n",
            &format!("inputs: ['src/**']\n{extra}"),
        );
        let stderr = stderr_of(&config);
        assert!(
            stderr.contains("`build`, which it needs"),
            "{extra}\n{stderr}"
        );
    }
}

#[test]
fn an_action_named_in_another_case_warns_too() {
    let config =
        config("", false).replace("actions/download-artifact", "Actions/Download-Artifact");
    assert!(stderr_of(&config).contains(CODE));
}

/// A GitHub matrix the planner plans as one unit still checks each entry's own pass when the plan
/// runs it, so a job that downloads from it may get nothing: it warns, pointing to a cigen
/// `matrix:`.
#[test]
fn under_the_planner_a_planned_github_matrix_warns() {
    let extra = "        github:\n          strategy:\n            matrix:\n              rust: [stable, beta]\n";
    let config = config("    skip: planner\n", false).replace(
        "inputs: ['src/**']\n",
        &format!("inputs: ['src/**']\n{extra}"),
    );
    let stderr = stderr_of(&config);
    assert!(
        stderr.contains("`build`, which it needs, runs GitHub's own matrix")
            && stderr.contains("cigen `matrix:`"),
        "{stderr}"
    );
}
