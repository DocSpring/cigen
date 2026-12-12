//! `cigen plan --circleci-continue --restores JOB=NEED`: a need whose `artifacts:` a running job
//! restores leaves on its own pass, as an `after` one does. Without the edge it stays, since the
//! job takes its outputs.

mod support;

use std::path::Path;

const MAIN: &str = "version: 2.1
jobs:
  build: { docker: [{ image: cimg/base:current }], steps: [{ run: make }] }
  test: { docker: [{ image: cimg/base:current }], steps: [{ run: make test }] }
workflows:
  ci:
    jobs: [build, { test: { requires: [build] } }]
";

/// Plans MAIN with `build` passed and the extra arguments, and returns the planned config and
/// what cigen printed on stderr.
fn plan(dir: &Path, extra: &[&str]) -> (String, String) {
    std::fs::write(dir.join("main.yml"), MAIN).unwrap();
    std::fs::create_dir_all(dir.join("passed")).unwrap();
    std::fs::write(dir.join("passed/build"), "").unwrap();
    let output = support::cigen()
        .current_dir(dir)
        .args([
            "plan",
            "--circleci-continue",
            "main.yml",
            "--passed",
            "passed",
            "--output",
            "out.yml",
        ])
        .args(extra)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{stderr}");
    (
        std::fs::read_to_string(dir.join("out.yml")).unwrap(),
        stderr,
    )
}

#[test]
fn a_restored_need_leaves_on_its_pass_while_the_job_runs() {
    let dir = tempfile::tempdir().unwrap();
    let (planned, _) = plan(dir.path(), &["--restores", "test=build"]);
    let root: serde_yaml::Value = serde_yaml::from_str(&planned).unwrap();
    let jobs = format!("{:?}", root["workflows"]["ci"]["jobs"]);
    assert!(jobs.contains("test"), "{planned}");
    assert!(!jobs.contains("build"), "{planned}");

    // Without the edge, `test` takes `build`'s outputs, so `build` runs.
    let (planned, _) = plan(dir.path(), &[]);
    let root: serde_yaml::Value = serde_yaml::from_str(&planned).unwrap();
    assert!(
        format!("{:?}", root["workflows"]["ci"]["jobs"]).contains("build"),
        "{planned}"
    );
}

#[test]
fn a_restored_edge_must_be_a_requires_edge() {
    let dir = tempfile::tempdir().unwrap();
    // A plan that fails falls back to every job, with a warning naming the edge.
    let (planned, warning) = plan(dir.path(), &["--restores", "build=test"]);
    assert_eq!(planned, MAIN);
    let (_, shape) = plan(dir.path(), &["--restores", "test"]);
    let (_, unknown) = plan(dir.path(), &["--restores", "test=deploy"]);
    let (_, after) = plan(dir.path(), &["--after", "build=test"]);
    let shown = format!("{warning}\n{shape}\n{unknown}\n{after}");
    assert!(
        shown.contains("`--restores build=test`: `build` doesn't require `test`"),
        "{shown}"
    );
    assert!(
        shown.contains("`--restores test=deploy`: there's no job called `deploy`"),
        "{shown}"
    );
    assert!(
        shown.contains("`--after build=test`: `build` doesn't require `test`"),
        "{shown}"
    );
    assert!(
        shown.contains("`--restores test` should be `<job>=<a need whose artifacts it restores>`"),
        "{shown}"
    );
}
