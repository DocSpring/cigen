//! Processes a job's steps leave running (`cmd &`, a server never stopped) live on for the
//! steps after them, and die when the job ends, as GitHub's runner kills them.

use crate::support;

use std::process::Command;
use std::time::{Duration, Instant};
use support::background::run;

/// Whether process `pid` has exited: no such process, or a zombie no one has reaped yet. In a
/// container whose PID 1 never reaps the orphans it adopts (GitHub's container jobs run
/// `tail -f /dev/null` there), a killed process stays a zombie, which `kill -0` still finds.
fn exited(pid: &str) -> bool {
    let pid = pid.trim();
    if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        // The state follows the command name, which is in parentheses.
        return stat
            .rsplit_once(')')
            .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z'));
    }
    if std::path::Path::new("/proc/self/stat").exists() {
        return true;
    }
    // No /proc (macOS).
    let output = Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&output.stdout);
    stat.trim().is_empty() || stat.trim_start().starts_with('Z')
}

/// Whether the process whose pid is in `pidfile` is gone within a few seconds (an orphan is
/// reaped by whatever adopted it).
fn gone(pidfile: &std::path::Path) -> bool {
    let pid = std::fs::read_to_string(pidfile).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !exited(&pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    exited(&pid)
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
