//! For tests: whether a process a step started has gone. `tests/mockci_step_processes.rs`
//! includes this file too (`#[path]`), so it uses only `std`.
//!
//! It decides once: the look that ends the wait is the answer, never a second look after it.
//! Two looks in a row can disagree (#361, #340: the wait ended on "gone" and the assert then
//! saw a live process, in well under the wait's limit), and a test must not hang on that. And
//! only "no such process" or a zombie counts as gone: any other error reading `/proc` (too many
//! open files) says nothing about the process, so it fails the test rather than passing it.

use std::time::{Duration, Instant};

/// A process to watch, by pid.
pub struct Watch {
    pid: String,
}

impl Watch {
    /// Watches the process whose pid `text` holds (a pid file's contents). An empty or
    /// non-numeric pid panics: polling `/proc//stat` would read `/proc/stat`, which never goes.
    pub fn new(text: &str) -> Self {
        let pid = text.trim().to_string();
        assert!(
            !pid.is_empty() && pid.bytes().all(|byte| byte.is_ascii_digit()),
            "not a pid: {text:?}"
        );
        Self { pid }
    }

    /// Whether it has exited: no such process, or a zombie no one has reaped yet. In a
    /// container whose PID 1 never reaps the orphans it adopts (GitHub's container jobs run
    /// `tail -f /dev/null` there), a killed process stays a zombie, which `kill -0` still finds.
    pub fn exited(&self) -> bool {
        let pid = &self.pid;
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            // The state follows the command name, which is in parentheses.
            Ok(stat) => stat
                .rsplit_once(')')
                .map(|(_, rest)| rest.trim_start().starts_with('Z'))
                .unwrap_or_else(|| {
                    panic!("/proc/{pid}/stat doesn't read as a process's: {stat:?}")
                }),
            // ESRCH: the process went between opening the file and reading it.
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    || error.raw_os_error() == Some(3) =>
            {
                if std::path::Path::new("/proc/self/stat").exists() {
                    return true;
                }
                // No /proc (macOS): gone unless `ps` finds it running.
                !ps_running(pid)
            }
            Err(error) => panic!("reading /proc/{pid}/stat: {error}"),
        }
    }

    /// Whether it exits within `limit`, from the one look that ends the wait.
    pub fn exits_within(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            if self.exited() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Whether `ps` finds the process, and it isn't a zombie.
fn ps_running(pid: &str) -> bool {
    let output = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .expect("running ps");
    let stat = String::from_utf8_lossy(&output.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}
