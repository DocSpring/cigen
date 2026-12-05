//! Processes a job's steps leave running (`cmd &`, a server never stopped) live on for the
//! steps after them, and die when the job ends, as GitHub's runner kills them.

mod support;

use std::process::Command;
use std::time::{Duration, Instant};
use support::background::run;

fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// Whether the process whose pid is in `pidfile` is gone within a few seconds (an orphan is
/// reaped by whatever adopted it).
fn gone(pidfile: &std::path::Path) -> bool {
    let pid = std::fs::read_to_string(pidfile).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(&pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    !alive(&pid)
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
