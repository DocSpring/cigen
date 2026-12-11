//! #626: a first `cigen validate` on a real project may refuse many steps. With two or more,
//! the text output ends with one short summary: how many steps in how many jobs, the two ways
//! out (`trust_inputs` on the step, `strict_inputs: false`) and where the docs explain them.

mod support;

use support::fixture_repo::FixtureRepo;

/// A step cigen refuses: it runs a script a variable names.
const REFUSED: &str = "          - run: sh \"$LINT_SCRIPT\"\n";

/// The stderr of `cigen validate` on a config with `jobs`, each `(name, steps)`.
fn validate(jobs: &[(&str, &[&str])]) -> String {
    let jobs: String = jobs
        .iter()
        .map(|(name, steps)| {
            format!(
                "      {name}:\n        image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n{}",
                steps.concat()
            )
        })
        .collect();
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: github\nworkflows:\n  ci:\n    jobs:\n{jobs}"),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn several_refused_steps_end_with_one_summary() {
    let stderr = validate(&[("lint", &[REFUSED, REFUSED]), ("test", &[REFUSED])]);
    let summary = stderr
        .split("lists them as data.\n")
        .nth(1)
        .unwrap_or_else(|| panic!("{stderr}"));
    assert!(
        summary.starts_with("cigen refused 3 steps in 2 jobs."),
        "{stderr}"
    );
    assert!(summary.contains("`trust_inputs: \"<why>\"`"), "{stderr}");
    assert!(summary.contains("`strict_inputs: false`"), "{stderr}");
    assert!(
        summary.contains("https://cigen.dev/docs/inputs/#trusting-a-step"),
        "{stderr}"
    );
    assert_eq!(summary.trim_end().lines().count(), 3, "{stderr}");
}

#[test]
fn one_refused_step_needs_no_summary() {
    let stderr = validate(&[("lint", &[REFUSED])]);
    assert!(stderr.contains("trust_inputs:"), "{stderr}");
    assert!(!stderr.contains("cigen refused 1"), "{stderr}");
    assert!(
        stderr.trim_end().ends_with("lists them as data."),
        "{stderr}"
    );
}
