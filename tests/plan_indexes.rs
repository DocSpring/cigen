//! Every golden fixture with a planner, generated afresh by this build, numbers its planned jobs
//! consistently: the plan job's steps agree, and each job and the gate read only their own
//! indexes (`support/plan_indexes.rs`). `docs_examples.rs` runs the same check on every docs
//! example that generates a plan.

mod support;

use std::path::Path;
use support::plan_indexes::check;
use support::planner_steps::planned_fixture_workflows;
use walkdir::WalkDir;

/// `fixture` (its config and files, not its generated output) generated into a new directory:
/// the workflow at `workflow`'s path there.
fn generated(fixture: &Path, workflow: &Path) -> String {
    let project = tempfile::tempdir().unwrap();
    for entry in WalkDir::new(fixture).into_iter().filter_map(Result::ok) {
        let relative = entry.path().strip_prefix(fixture).unwrap();
        if relative.starts_with(".github") || relative.starts_with(".circleci") {
            continue;
        }
        let target = project.path().join(relative);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&target).unwrap();
        } else if entry.file_type().is_file() {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
    let config = if project.path().join("cigen.yml").exists() {
        project.path().join("cigen.yml")
    } else {
        project.path().join(".cigen")
    };
    let output = support::cigen()
        .current_dir(project.path())
        .arg("generate")
        .arg("--config")
        .arg(&config)
        .arg("--output")
        .arg(project.path().join("out"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}: {}",
        fixture.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    let relative = workflow.strip_prefix(fixture).unwrap();
    std::fs::read_to_string(project.path().join("out").join(relative)).unwrap()
}

#[test]
fn every_planned_fixture_reads_only_its_own_indexes() {
    let fixtures = planned_fixture_workflows();
    assert!(fixtures.len() >= 8, "{} fixtures", fixtures.len());
    let failures: Vec<String> = fixtures
        .iter()
        .filter_map(|(path, root)| check(&path.display().to_string(), &generated(root, path)).err())
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// The check fails a workflow whose jobs read another job's index.
#[test]
fn a_swapped_pair_fails_the_check() {
    let (path, _) = planned_fixture_workflows()
        .into_iter()
        .find(|(path, _)| path.to_string_lossy().contains("github_outputs/"))
        .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(check("github_outputs", &text), Ok(()));
    // `test` reads `build`'s decision.
    let swapped = text.replace(
        "needs.cigen_plan.outputs.plan_1 ",
        "needs.cigen_plan.outputs.plan_0 ",
    );
    assert_ne!(swapped, text);
    let error = check("github_outputs", &swapped).unwrap_err();
    assert!(
        error.contains("`test` (index 1) doesn't read plan_1"),
        "{error}"
    );
    // The decide step numbers the jobs another way than the hashes step.
    let renumbered = text.replace("--github-job build#0 \\", "--github-job build#1 \\");
    assert_ne!(renumbered, text);
    let error = check("github_outputs", &renumbered).unwrap_err();
    assert!(
        error.contains("the decide step numbers the jobs"),
        "{error}"
    );
}
