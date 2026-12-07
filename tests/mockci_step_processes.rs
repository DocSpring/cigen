//! Processes a job's steps leave running (`cmd &`, a server never stopped) live on for the
//! steps after them, and die when the job ends, as GitHub's runner kills them.

mod support;

use std::time::Duration;
use support::background::run;

#[path = "../crates/mockci/src/process_watch.rs"]
mod process_watch;

/// Whether the process whose pid is in `pidfile` is gone within a few seconds (an orphan is
/// reaped by whatever adopted it), decided by the one look that ends the wait.
fn gone(pidfile: &std::path::Path) -> bool {
    process_watch::Watch::new(&std::fs::read_to_string(pidfile).unwrap())
        .exits_within(Duration::from_secs(5))
}

#[test]
fn a_process_a_step_left_running_lives_until_the_job_ends() {
    let temp = tempfile::tempdir().unwrap();
    let pidfile = temp.path().join("foreground.pid");
    let pid = pidfile.display();
    let report = run(&format!(
        "      - run: sleep 300 > /dev/null 2>&1 & echo $! > '{pid}'
      - name: still running
        run: kill -0 \"$(cat '{pid}')\"
"
    ));
    assert_eq!(
        report.job("job").step("still running").conclusion,
        cigen_mockci::Outcome::Success,
        "{report}"
    );
    assert!(
        gone(&pidfile),
        "a foreground step's process outlived the job"
    );

    let pidfile = temp.path().join("background.pid");
    let pid = pidfile.display();
    let report = run(&format!(
        "      - id: server
        background: true
        run: sleep 300 > /dev/null 2>&1 & echo $! > '{pid}'
"
    ));
    assert_eq!(
        report.job("job").result,
        cigen_mockci::Outcome::Success,
        "{report}"
    );
    assert!(
        gone(&pidfile),
        "a background step's process outlived the job"
    );
}

/// A step that leaves a process running and then fails to run (a bad `GITHUB_OUTPUT` line, an
/// error rather than a failure) still leaves nothing behind, in the foreground or the
/// background.
#[test]
fn a_step_that_errors_leaves_no_process_behind() {
    let temp = tempfile::tempdir().unwrap();
    for background in ["", "        background: true\n"] {
        let pidfile = temp.path().join(format!("{}.pid", background.len()));
        let pid = pidfile.display();
        let repo = support::fixture_repo::FixtureRepo::new();
        repo.write(
            support::background::WORKFLOW,
            &format!(
                "on: push\njobs:\n  job:\n    runs-on: ubuntu-latest\n    steps:\n      - id: leaves\n{background}        run: |\n          sleep 300 >/dev/null 2>&1 & echo $! > '{pid}'\n          echo badline >> \"$GITHUB_OUTPUT\"\n"
            ),
        );
        let sha = repo.commit("initial");
        let mut sim = cigen_mockci::Simulator::new(repo.path()).unwrap();
        let result = sim.run(
            support::background::WORKFLOW,
            &cigen_mockci::Event::Push {
                branch: "main".into(),
                sha,
            },
        );
        assert!(
            result.is_err(),
            "{background:?}: the bad line must fail the run"
        );
        assert!(
            gone(&pidfile),
            "{background:?}: the process outlived the error"
        );
    }
}
