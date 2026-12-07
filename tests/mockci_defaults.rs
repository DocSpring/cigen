//! `defaults.run` in mockci: a workflow's and a job's `shell` and `working-directory`, the job's
//! winning key by key, and a step's own `working-directory` over both, as GitHub documents.

mod support;

use cigen_mockci::{Event, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

#[test]
fn run_defaults_set_where_run_steps_start() {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        r#"on: push
defaults:
  run:
    working-directory: a
jobs:
  workflow_default:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - run: basename "$PWD"
  job_default:
    runs-on: ubuntu-latest
    defaults:
      run:
        working-directory: b
    steps:
      - uses: actions/checkout@v4
      - run: basename "$PWD"
      - run: basename "$PWD"
        working-directory: a
"#,
    )
    .write("a/.keep", "")
    .write("b/.keep", "");
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let run = sim
        .run(
            WORKFLOW,
            &Event::Push {
                branch: "main".into(),
                sha,
            },
        )
        .unwrap();
    let log = |job: &str, step: usize| run.job(job).steps[step].log.trim().to_string();
    assert_eq!(log("workflow_default", 1), "a", "{run}");
    assert_eq!(log("job_default", 1), "b", "{run}");
    assert_eq!(log("job_default", 2), "a", "{run}");
}

#[test]
fn an_unknown_run_default_is_an_error() {
    let error = cigen_mockci::workflow::parse(
        "on: push\ndefaults:\n  run:\n    working_directory: a\njobs:\n  x:\n    runs-on: ubuntu-latest\n    steps:\n      - run: 'true'\n",
    )
    .unwrap_err();
    assert!(
        format!("{error:#}").contains("working_directory"),
        "{error:#}"
    );
}

/// A container job's run step with no `shell:` of its own or from `defaults.run` runs as
/// `sh -e {0}`, as the runner runs it in the container, not bash as on the host (#345).
#[test]
fn a_container_step_with_no_shell_runs_sh() {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        r#"on: push
jobs:
  host:
    runs-on: ubuntu-latest
    steps:
      - run: ps -o comm= -p $$
  container:
    runs-on: ubuntu-latest
    container: debian:bookworm
    steps:
      - run: ps -o comm= -p $$
      - run: ps -o comm= -p $$
        shell: bash
  defaulted:
    runs-on: ubuntu-latest
    container: debian:bookworm
    defaults:
      run:
        shell: bash
    steps:
      - run: ps -o comm= -p $$
"#,
    );
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let run = sim
        .run(
            WORKFLOW,
            &Event::Push {
                branch: "main".into(),
                sha,
            },
        )
        .unwrap();
    let log = |job: &str, step: usize| run.job(job).steps[step].log.trim().to_string();
    assert_eq!(log("host", 0), "bash", "{run}");
    assert_eq!(log("container", 0), "sh", "{run}");
    assert_eq!(log("container", 1), "bash", "{run}");
    assert_eq!(log("defaulted", 0), "bash", "{run}");
}
