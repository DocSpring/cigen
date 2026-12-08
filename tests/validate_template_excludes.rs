//! `cigen validate` warns when a template's input exclude removes a file the job's own include
//! names (#449, after #451): the job doesn't hash it, so it skips when only that file changes.

mod support;

use serde_json::Value;
use support::fixture_repo::FixtureRepo;

fn config(job_inputs: &str) -> String {
    format!(
        "provider: github
input_groups:
  guides: ['guides/**']
templates:
  node:
    image: ubuntu-latest
    inputs: {{ include: ['src/**'], exclude: ['**/*.md'] }}
workflows:
  ci:
    jobs:
      docs:
        extends: node
        inputs: {job_inputs}
        steps: [{{ run: make docs }}]
"
    )
}

fn warnings(job_inputs: &str) -> Vec<String> {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(job_inputs))
        .write("src/a.ts", "a\n")
        .write("src/notes.md", "notes\n")
        .write("docs/intro.md", "intro\n")
        .write("docs/usage.md", "usage\n")
        .write("docs/logo.svg", "<svg/>\n")
        .write("guides/start.md", "start\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|warning| warning["code"] == "template_exclude_removes_job_input")
        .map(|warning| warning["message"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_template_exclude_that_removes_the_jobs_own_input_is_a_warning() {
    assert_eq!(
        warnings("['docs/**']"),
        [
            "job `docs`: template `node`'s exclude `**/*.md` removes `docs/intro.md` and 1 more, \
             which the job's own input `docs/**` names, so the job doesn't hash it; narrow the \
             exclude, or move it into the jobs that want it"
        ]
    );
    // Through an input group the job lists.
    assert_eq!(
        warnings("['@guides']"),
        [
            "job `docs`: template `node`'s exclude `**/*.md` removes `guides/start.md`, which the \
             job's own input `guides/**` names, so the job doesn't hash it; narrow the exclude, \
             or move it into the jobs that want it"
        ]
    );
}

/// Removing what only the template's own include matches is what the exclude is for.
#[test]
fn an_exclude_that_leaves_the_jobs_own_inputs_is_not() {
    assert_eq!(warnings("['docs/*.svg']"), Vec::<String>::new());
}
