//! mockci models a Windows runner on its Linux host (#45): a `windows-*` label makes
//! `runner.os` and `RUNNER_OS` say `Windows`, a `shell: bash` step runs in bash, and a run step
//! that GitHub would give PowerShell (no `shell:` of its own or from `defaults.run`) is refused.
//! Its checkout has `core.autocrlf=true`, as GitHub's Windows images do.

use crate::support;

use cigen_mockci::{Event, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

fn run(job: &str) -> anyhow::Result<cigen_mockci::RunReport> {
    run_workflow(&format!("on: push\njobs:\n  test:\n{job}"))
}

fn run_workflow(workflow: &str) -> anyhow::Result<cigen_mockci::RunReport> {
    let repo = FixtureRepo::new();
    repo.write(WORKFLOW, workflow);
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.run(
        WORKFLOW,
        &Event::Push {
            branch: "main".into(),
            sha,
        },
    )
}

#[test]
fn a_windows_label_says_windows() {
    let report = run(
        "    runs-on: windows-latest\n    steps:\n      - name: Facts\n        shell: bash\n        run: echo \"os=${{ runner.os }} env=$RUNNER_OS\"\n",
    )
    .unwrap();
    let log = &report.job("test").step("Facts").log;
    assert!(log.contains("os=Windows env=Windows"), "{report}");
}

#[test]
fn a_step_that_would_get_powershell_is_refused() {
    let error =
        run("    runs-on: windows-2025\n    steps:\n      - name: Plain\n        run: echo hi\n")
            .unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("step `Plain` of job `test` has no `shell:` on a Windows runner"),
        "{message}"
    );
}

#[test]
fn a_default_shell_counts() {
    let report = run(
        "    runs-on: windows-latest\n    defaults:\n      run:\n        shell: bash\n    steps:\n      - name: Plain\n        run: echo hi\n",
    )
    .unwrap();
    assert!(report.job("test").ran("Plain"), "{report}");
}

#[test]
fn a_workflow_default_shell_counts() {
    let report = run_workflow(
        "on: push\ndefaults:\n  run:\n    shell: bash\njobs:\n  test:\n    runs-on: windows-latest\n    steps:\n      - name: Plain\n        run: echo hi\n",
    )
    .unwrap();
    assert!(report.job("test").ran("Plain"), "{report}");
}

#[test]
fn other_labels_are_unchanged() {
    let report = run(
        "    runs-on: macos-15\n    steps:\n      - name: Facts\n        run: echo \"os=${{ runner.os }}\"\n",
    )
    .unwrap();
    assert!(
        report.job("test").step("Facts").log.contains("os=macOS"),
        "{report}"
    );
}

/// GitHub's Windows images set `core.autocrlf=true`, so a checkout there has CRLF text, except
/// where `.gitattributes` pins LF; a Linux checkout keeps LF.
#[test]
fn a_windows_checkout_has_crlf_text() {
    let repo = FixtureRepo::new();
    let job = |runner: &str| {
        format!(
            "  {runner}:\n    runs-on: {runner}-latest\n    steps:\n      - uses: actions/checkout@v4\n      - name: Endings\n        shell: bash\n        run: od -c notes.txt | head -1; od -c pinned.sh | head -1\n"
        )
    };
    repo.write(
        WORKFLOW,
        &format!("on: push\njobs:\n{}{}", job("windows"), job("ubuntu")),
    )
    .write("notes.txt", "one\ntwo\n")
    .write("pinned.sh", "echo hi\n")
    .write(".gitattributes", "*.sh text eol=lf\n");
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = sim
        .run(
            WORKFLOW,
            &Event::Push {
                branch: "main".into(),
                sha,
            },
        )
        .unwrap();
    let windows = &report.job("windows").step("Endings").log;
    assert!(windows.contains("o   n   e  \\r  \\n"), "{report}");
    assert!(
        windows.contains("e   c   h   o       h   i  \\n"),
        "{report}"
    );
    let ubuntu = &report.job("ubuntu").step("Endings").log;
    assert!(!ubuntu.contains("\\r"), "{report}");
}
