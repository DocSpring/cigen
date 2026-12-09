//! Running one command input: `bash --noprofile --norc -eo pipefail -c '<command>'` from the
//! project's root, stdin closed, stderr passed through to the log, stdout captured up to
//! [`MAX_OUTPUT`]. A timeout kills the command's whole process group, so what a command starts
//! (`gh`, a pipeline, a background child) is killed with it. A child that leaves the group (it
//! calls `setsid`, or a daemon that detaches) survives; cigen stops waiting for it all the same.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The most output a command input may print: more fails it, and the job runs.
pub const MAX_OUTPUT: usize = 1024 * 1024;

/// A command that ran to the end and printed something.
#[derive(Debug, Clone)]
pub(super) struct Ran {
    pub stdout: Vec<u8>,
    pub duration: Duration,
}

/// Why a command gave no value, and how long it took to find out.
#[derive(Debug, Clone)]
pub(super) struct Failed {
    pub reason: String,
    pub duration: Duration,
}

pub(super) fn run(command: &str, timeout: Duration, dir: &Path) -> Result<Ran, Failed> {
    let started = Instant::now();
    let failed = |reason: String| Failed {
        reason,
        duration: started.elapsed(),
    };
    let mut bash = Command::new("bash");
    bash.args(["--noprofile", "--norc", "-eo", "pipefail", "-c", command])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        bash.process_group(0);
    }
    let mut child = bash
        .spawn()
        .map_err(|error| failed(format!("it couldn't start ({error})")))?;
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = (&mut stdout)
            .take(MAX_OUTPUT as u64 + 1)
            .read_to_end(&mut bytes);
        let _ = sender.send(read.map(|_| bytes));
    });
    let timed_out = || {
        format!(
            "it didn't finish within its timeout of {} s",
            timeout.as_secs()
        )
    };
    let stdout = match receiver.recv_timeout(timeout) {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(error)) => {
            kill(&mut child);
            return Err(failed(format!("its output couldn't be read ({error})")));
        }
        Err(_) => {
            kill(&mut child);
            return Err(failed(timed_out()));
        }
    };
    if stdout.len() > MAX_OUTPUT {
        kill(&mut child);
        return Err(failed("it printed more than 1 MiB".to_string()));
    }
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= timeout => {
                kill(&mut child);
                return Err(failed(timed_out()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(error) => {
                kill(&mut child);
                return Err(failed(format!("waiting for it failed ({error})")));
            }
        }
    };
    match status.code() {
        Some(0) if stdout.is_empty() => Err(failed("it printed nothing".to_string())),
        Some(0) => Ok(Ran {
            stdout,
            duration: started.elapsed(),
        }),
        Some(code) => Err(failed(format!("it exited with status {code}"))),
        None => Err(failed("a signal stopped it".to_string())),
    }
}

/// Kills the command's process group, then the command itself, and reaps it.
fn kill(child: &mut Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-s", "KILL", "--", &format!("-{}", child.id())])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}
