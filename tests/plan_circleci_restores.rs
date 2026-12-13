//! `cigen plan --circleci-continue --restores JOB=NEED`: a need whose `artifacts:` a running job
//! restores leaves on its own pass, as an `after` one does. Without the edge it stays, since the
//! job takes its outputs.

mod support;

use std::path::Path;

/// `test` takes `build`'s outputs: the attach for when `build` runs, and the restore (its keys
/// unfilled) for when it skips.
const MAIN: &str = r#"version: 2.1
jobs:
  build: { docker: [{ image: cimg/base:current }], steps: [{ run: make }] }
  test:
    docker: [{ image: cimg/base:current }]
    steps:
      - attach_workspace: { at: /tmp/cigen/workspace }
      - restore_cache:
          name: Restore build's outputs
          keys: ["cigen-outputs-v1-build-unplanned-branch:{{ .Branch }}:"]
      - run: { name: Unpack build's outputs, environment: { CIGEN_SKIPPED: "" }, command: unpack }
      - run: make test
workflows:
  ci:
    jobs: [build, { test: { requires: [build] } }]
"#;

/// Plans MAIN with `build` passed and the extra arguments, and returns the planned config and
/// what cigen printed on stderr.
fn plan(dir: &Path, extra: &[&str]) -> (String, String) {
    plan_main(dir, MAIN, extra)
}

fn plan_main(dir: &Path, main: &str, extra: &[&str]) -> (String, String) {
    std::fs::write(dir.join("main.yml"), main).unwrap();
    std::fs::create_dir_all(dir.join("passed")).unwrap();
    std::fs::create_dir_all(dir.join("hashes")).unwrap();
    std::fs::write(dir.join("passed/build"), "abc\n").unwrap();
    std::fs::write(dir.join("hashes/build"), "abc\n").unwrap();
    std::fs::write(dir.join("hashes/test"), "def\n").unwrap();
    let output = support::cigen()
        .current_dir(dir)
        .args([
            "plan",
            "--circleci-continue",
            "main.yml",
            "--passed",
            "passed",
            "--hash-dir",
            "hashes",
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
    // `test` restores the entry `build` saved with this hash, and reads it as skipped.
    let sum = cigen::outputs::circleci::checksum(b"abc\n");
    assert!(
        planned.contains(&format!("cigen-outputs-v1-build-{sum}-branch:")),
        "{planned}"
    );
    assert!(planned.contains("\"CIGEN_SKIPPED\": \"1\""), "{planned}");
    assert!(!planned.contains("attach_workspace"), "{planned}");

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

/// A job with no restore for a need the plan would skip would run without its outputs: the
/// plan fails, and every job runs.
#[test]
fn a_job_with_no_restore_step_holds_its_need() {
    let dir = tempfile::tempdir().unwrap();
    let main = "version: 2.1
jobs:
  build: { docker: [{ image: cimg/base:current }], steps: [{ run: make }] }
  test: { docker: [{ image: cimg/base:current }], steps: [{ run: make test }] }
workflows:
  ci:
    jobs: [build, { test: { requires: [build] } }]
";
    let (planned, warning) = plan_main(dir.path(), main, &["--restores", "test=build"]);
    assert_eq!(planned, main);
    assert!(
        warning.contains("`test` has no step restoring `build`'s outputs"),
        "{warning}"
    );
}
