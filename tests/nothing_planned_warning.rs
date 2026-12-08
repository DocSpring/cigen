//! When a `skip: planner` workflow ends up with no planned job, it gets no planner and every job
//! runs every time: `cigen generate` and `cigen validate` warn, giving each job's reason
//! (`nothing_planned` in `--format json`).

mod support;

use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;
use support::planner::fixture_with;

/// Every job checks out elsewhere, so the planner plans none of them.
fn nothing_planned() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         build:\n        image: rust:latest\n        inputs: ['src/**']\n        \
         checkout:\n          path: app\n        \
         steps:\n          - run: { name: Build, command: sh app/src/build.sh }\n",
    )
    .write("src/build.sh", "echo building\n");
    repo
}

const WARNING: &str = "warning: workflow `ci` has `skip: planner`, but the planner can plan none of its jobs, so it gets no planner and every job runs every time:\n  - `build`: its checkout sets `path`, `repository` or `github-server-url`";

#[test]
fn generate_and_validate_say_why_nothing_is_planned() {
    let repo = nothing_planned();
    let stderr = |args: &[&str]| {
        let output = support::cigen()
            .current_dir(repo.path())
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    let generated = stderr(&["generate", "--config", ".cigen"]);
    assert!(generated.contains(WARNING), "{generated}");
    let validated = stderr(&["validate", "--config", ".cigen"]);
    assert!(validated.contains(WARNING), "{validated}");

    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["valid"], true);
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 2, "{report}");
    assert_eq!(warnings[0]["code"], "nothing_planned", "{report}");
    // The job the planner can't plan can't skip either (#389).
    assert_eq!(warnings[1]["code"], "job_never_skips", "{report}");
    assert!(
        warnings[1]["message"]
            .as_str()
            .unwrap()
            .starts_with("job `build` never skips: "),
        "{report}"
    );

    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let generated: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        generated["warnings"][0]["code"], "nothing_planned",
        "{generated}"
    );
    assert!(
        warnings[0]["message"]
            .as_str()
            .unwrap()
            .contains("`build`: its checkout sets `path`"),
        "{report}"
    );
}

#[test]
fn a_planned_workflow_or_one_without_the_planner_gets_no_warning() {
    let repo = fixture_with("", "");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--config", ".cigen"])
        .output()
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("warning"),
        "{output:?}"
    );

    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        \
         inputs: ['src/**']\n        checkout:\n          path: app\n        steps:\n          - run: make\n",
    )
    .write("src/build.sh", "echo building\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("warning"),
        "{output:?}"
    );
}
