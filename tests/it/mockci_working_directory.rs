//! `defaults.run.working-directory`, as GitHub applies it: a `run` step runs in its own
//! `working-directory`, else its job's default, else its workflow's, each relative to
//! `GITHUB_WORKSPACE`.

use crate::support;

use cigen_mockci::{Event, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

/// Runs `workflow` in a repository with `a/` and `b/`, and returns the report.
fn run(workflow: &str) -> RunReport {
    let repo = FixtureRepo::new();
    repo.write("a/marker", "a\n")
        .write("b/marker", "b\n")
        .write(WORKFLOW, workflow);
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.run(
        WORKFLOW,
        &Event::Push {
            branch: "main".into(),
            sha,
        },
    )
    .unwrap()
}

/// A step that prints where it ran, relative to the workspace.
const WHERE: &str = "run: echo \"in ${PWD#\"$GITHUB_WORKSPACE\"}\"";

fn ran_in(report: &RunReport, step: &str) -> String {
    let log = &report.job("test").step(step).log;
    log.lines()
        .find_map(|line| line.strip_prefix("in "))
        .unwrap_or_else(|| panic!("step `{step}` printed no `in` line\n{report}"))
        .to_string()
}

#[test]
fn the_workflows_default_applies_to_every_run_step() {
    let report = run(&format!(
        "on: push\ndefaults:\n  run:\n    working-directory: a\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - name: Where\n        {WHERE}\n      - name: Read\n        run: cat marker\n"
    ));
    assert_eq!(ran_in(&report, "Where"), "/a", "{report}");
    assert!(
        report.job("test").step("Read").log.contains('a'),
        "{report}"
    );
}

#[test]
fn a_jobs_default_overrides_the_workflows() {
    let report = run(&format!(
        "on: push\ndefaults:\n  run:\n    working-directory: a\njobs:\n  test:\n    runs-on: ubuntu-latest\n    defaults:\n      run:\n        working-directory: b\n    steps:\n      - uses: actions/checkout@v4\n      - name: Where\n        {WHERE}\n  other:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - name: Where\n        {WHERE}\n"
    ));
    assert_eq!(ran_in(&report, "Where"), "/b", "{report}");
    let other = &report.job("other").step("Where").log;
    assert!(
        other.contains("in /a"),
        "the workflow's default still applies to `other`\n{report}"
    );
}

#[test]
fn a_steps_own_working_directory_wins() {
    let report = run(&format!(
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    defaults:\n      run:\n        working-directory: a\n    steps:\n      - uses: actions/checkout@v4\n      - name: Where\n        working-directory: b\n        {WHERE}\n      - name: Default\n        {WHERE}\n"
    ));
    assert_eq!(ran_in(&report, "Where"), "/b", "{report}");
    assert_eq!(ran_in(&report, "Default"), "/a", "{report}");
}

#[test]
fn with_no_default_a_step_runs_in_the_workspace() {
    let report = run(&format!(
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    defaults:\n      run:\n        shell: bash\n    steps:\n      - uses: actions/checkout@v4\n      - name: Where\n        {WHERE}\n"
    ));
    assert_eq!(ran_in(&report, "Where"), "", "{report}");
}

#[test]
fn defaults_run_refuses_unknown_keys_and_the_expressions_mockci_cant_evaluate() {
    let parse = |defaults: &str| {
        cigen_mockci::workflow::parse(&format!(
            "on: push\ndefaults:\n  run:\n{defaults}jobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: 'true'\n"
        ))
    };
    let error = parse("    working-directory: ${{ github.workspace }}/a\n").unwrap_err();
    assert!(
        format!("{error:#}")
            .contains("doesn't evaluate expressions in `defaults.run.working-directory` yet"),
        "mockci says it can't evaluate them, rather than run the step elsewhere: {error:#}"
    );
    let error = parse("    shel: bash\n").unwrap_err();
    assert!(format!("{error:#}").contains("shel"), "{error:#}");
}

/// A background step runs where a foreground one would: in the job's default.
#[test]
fn a_background_step_runs_in_the_default_too() {
    let report = run(&format!(
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    defaults:\n      run:\n        working-directory: b\n    steps:\n      - uses: actions/checkout@v4\n      - name: Where\n        id: where\n        background: true\n        {WHERE}\n      - name: Read\n        background: true\n        run: cat marker\n      - wait-all:\n"
    ));
    assert_eq!(ran_in(&report, "Where"), "/b", "{report}");
    assert!(
        report.job("test").step("Read").log.contains('b'),
        "{report}"
    );
}
