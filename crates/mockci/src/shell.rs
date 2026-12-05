//! Runs a `run:` step the way a Linux GitHub runner does, including the files a step writes
//! to set outputs (`GITHUB_OUTPUT`), environment (`GITHUB_ENV`) and `PATH` (`GITHUB_PATH`).

use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub struct ShellResult {
    pub success: bool,
    pub log: String,
    pub outputs: BTreeMap<String, String>,
    pub env: BTreeMap<String, String>,
    pub path: Vec<String>,
    /// It was still running when it was told to stop, and was stopped.
    pub killed: bool,
    /// Its process group, which processes it left running are still in: the job kills it when
    /// it ends, as GitHub's runner kills what its steps left behind.
    pub group: Option<u32>,
}

/// When to stop a step still running, as GitHub stops a cancelled one: `SIGTERM` to its process
/// group `after` its start, then `SIGKILL` once `grace` more has passed.
#[derive(Debug, Clone, Copy)]
pub struct Stop {
    pub after: Duration,
    pub grace: Duration,
}

/// The command line for a `shell:` value, as GitHub documents it for Linux runners.
fn shell_command(shell: Option<&str>) -> Result<Vec<String>> {
    let template = match shell {
        None => "bash -e {0}",
        Some("bash") => "bash --noprofile --norc -eo pipefail {0}",
        Some("sh") => "sh -e {0}",
        Some(custom) if custom.contains("{0}") => custom,
        Some(other) => bail!("mockci doesn't support `shell: {other}`"),
    };
    Ok(template.split_whitespace().map(str::to_string).collect())
}

/// Runs `script`. With a `stop`, a script still running then is stopped, with every process it
/// started.
pub fn run(
    script: &str,
    shell: Option<&str>,
    cwd: &Path,
    env: &BTreeMap<String, String>,
    extra_path: &[String],
    temp: &Path,
    stop: Option<Stop>,
) -> Result<ShellResult> {
    let script_path = temp.join("step.sh");
    let output_path = temp.join("github_output");
    let env_path = temp.join("github_env");
    let path_path = temp.join("github_path");
    std::fs::write(&script_path, script)?;
    for file in [&output_path, &env_path, &path_path] {
        std::fs::write(file, "")?;
    }

    let mut argv = shell_command(shell)?;
    let script_arg = script_path.to_string_lossy().into_owned();
    for arg in &mut argv {
        *arg = arg.replace("{0}", &script_arg);
    }
    let host_path = std::env::var("PATH").unwrap_or_default();
    let path = extra_path
        .iter()
        .rev()
        .cloned()
        .chain(std::iter::once(host_path))
        .collect::<Vec<_>>()
        .join(":");

    let mut command = Command::new(&argv[0]);
    command.args(&argv[1..]).current_dir(cwd).env_clear();
    for name in ["HOME", "LANG", "USER"] {
        if let Ok(value) = std::env::var(name) {
            command.env(name, value);
        }
    }
    // The job gets its own `HOME`, so point the host's Rust toolchain at where it lives, as a
    // runner image sets `CARGO_HOME` and `RUSTUP_HOME` for the tools it ships.
    if let Ok(home) = std::env::var("HOME") {
        for (name, dir) in [("CARGO_HOME", ".cargo"), ("RUSTUP_HOME", ".rustup")] {
            let value = std::env::var(name).unwrap_or_else(|_| format!("{home}/{dir}"));
            command.env(name, value);
        }
    }
    command
        .envs(env)
        .env("PATH", path)
        .env("TMPDIR", temp)
        .env("GITHUB_OUTPUT", &output_path)
        .env("GITHUB_ENV", &env_path)
        .env("GITHUB_PATH", &path_path);
    let stdout_path = temp.join("step.stdout");
    let stderr_path = temp.join("step.stderr");
    command
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&stdout_path)?)
        .stderr(std::fs::File::create(&stderr_path)?);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .spawn()
        .with_context(|| format!("starting `{}`", argv.join(" ")))?;
    let group = child.id();
    let result = (|| {
        let (status, killed) = match stop {
            None => (child.wait()?, false),
            Some(stop) => wait_stopping(&mut child, stop)?,
        };
        let mut log = String::from_utf8_lossy(&std::fs::read(&stdout_path)?).into_owned();
        log.push_str(&String::from_utf8_lossy(&std::fs::read(&stderr_path)?));
        Ok(ShellResult {
            killed,
            group: cfg!(unix).then_some(group),
            success: status.success() && !killed,
            log,
            outputs: parse_key_values(&std::fs::read_to_string(&output_path)?)?,
            env: parse_key_values(&std::fs::read_to_string(&env_path)?)?,
            path: std::fs::read_to_string(&path_path)?
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(str::to_string)
                .collect(),
        })
    })();
    // A step that fails to run (a bad line in `GITHUB_OUTPUT`) hands back no group for the job
    // to kill, so what it left running dies here.
    if result.is_err() {
        signal_group(group, "KILL");
    }
    result
}

/// Waits for `child` until `stop.after`, then sends its process group `SIGTERM` (so a `trap`
/// can clean up) and, if it's still running `stop.grace` later, `SIGKILL`. True when it was
/// still running at `stop.after`.
fn wait_stopping(
    child: &mut std::process::Child,
    stop: Stop,
) -> Result<(std::process::ExitStatus, bool)> {
    if let Some(status) = wait_until(child, Instant::now() + stop.after)? {
        return Ok((status, false));
    }
    signal_group(child.id(), "TERM");
    if let Some(status) = wait_until(child, Instant::now() + stop.grace)? {
        return Ok((status, true));
    }
    signal_group(child.id(), "KILL");
    let _ = child.kill();
    Ok((child.wait()?, true))
}

/// `child`'s exit status if it ends before `deadline`.
fn wait_until(
    child: &mut std::process::Child,
    deadline: Instant,
) -> Result<Option<std::process::ExitStatus>> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Sends `signal` (`TERM`, `KILL`, or `0` to check) to every process in process group
/// `group`: the step's shell and whatever it started, a `sleep` or a server, that hasn't left
/// the group. True when the group had a process to send it to.
pub fn signal_group(group: u32, signal: &str) -> bool {
    #[cfg(unix)]
    return Command::new("kill")
        .args([&format!("-{signal}"), "--", &format!("-{group}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    #[cfg(not(unix))]
    {
        let _ = (group, signal);
        false
    }
}

/// Parses `name=value` lines and `name<<DELIMITER` blocks.
pub fn parse_key_values(text: &str) -> Result<BTreeMap<String, String>> {
    let mut values = BTreeMap::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.trim().is_empty() {
            continue;
        }
        if let Some((name, delimiter)) = line.split_once("<<")
            && !name.contains('=')
        {
            let mut body = Vec::new();
            loop {
                let next = lines
                    .next()
                    .with_context(|| format!("`{name}<<{delimiter}` is never closed"))?;
                if next == delimiter {
                    break;
                }
                body.push(next);
            }
            values.insert(name.to_string(), body.join("\n"));
        } else if let Some((name, value)) = line.split_once('=') {
            values.insert(name.to_string(), value.to_string());
        } else {
            bail!("invalid line in a GitHub command file: `{line}`");
        }
    }
    Ok(values)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn parses_single_line_and_heredoc_values() {
        let values = parse_key_values("a=1\nb<<EOF\nline 1\nline 2\nEOF\nc=x=y\n").unwrap();
        assert_eq!(values["a"], "1");
        assert_eq!(values["b"], "line 1\nline 2");
        assert_eq!(values["c"], "x=y");
    }

    #[test]
    fn runs_a_script_and_collects_outputs() {
        let temp = tempfile::tempdir().unwrap();
        let env = BTreeMap::from([("GREETING".to_string(), "hi".to_string())]);
        let result = run(
            "echo \"value=$GREETING\" >> \"$GITHUB_OUTPUT\"\necho FOO=bar >> \"$GITHUB_ENV\"\n",
            None,
            temp.path(),
            &env,
            &[],
            temp.path(),
            None,
        )
        .unwrap();
        assert!(result.success, "{}", result.log);
        assert_eq!(result.outputs["value"], "hi");
        assert_eq!(result.env["FOO"], "bar");
    }

    /// Whether process `pid` has exited: no such process, or a zombie no one has reaped yet. In a
    /// container whose PID 1 never reaps the orphans it adopts (GitHub's container jobs run
    /// `tail -f /dev/null` there), a killed process stays a zombie, which `kill -0` still finds.
    pub(crate) fn exited(pid: &str) -> bool {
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

    /// `SIGTERM` after `after_ms`, `SIGKILL` 5 s later.
    fn stop(after_ms: u64) -> Stop {
        Stop {
            after: Duration::from_millis(after_ms),
            grace: Duration::from_secs(5),
        }
    }

    /// GitHub sends `SIGTERM` first: a `trap` cleans up, and a script that exits then counts as
    /// stopped. One that ignores it is killed once the grace period has passed.
    #[test]
    fn a_stopped_script_gets_sigterm_then_sigkill_after_the_grace() {
        let temp = tempfile::tempdir().unwrap();
        let cleaned = temp.path().join("cleaned");
        let result = run(
            &format!(
                "trap 'echo cleaned > \"{}\"; exit 0' TERM\nsleep 60 &\nwait\n",
                cleaned.display()
            ),
            None,
            temp.path(),
            &BTreeMap::new(),
            &[],
            temp.path(),
            Some(stop(300)),
        )
        .unwrap();
        assert!(result.killed && !result.success, "{}", result.log);
        assert!(cleaned.exists(), "the TERM trap never ran");

        let started = Instant::now();
        let result = run(
            "trap '' TERM\nsleep 60\n",
            None,
            temp.path(),
            &BTreeMap::new(),
            &[],
            temp.path(),
            Some(Stop {
                after: Duration::from_millis(200),
                grace: Duration::from_secs(1),
            }),
        )
        .unwrap();
        assert!(result.killed && !result.success);
        let took = started.elapsed();
        assert!(
            took >= Duration::from_millis(1200) && took < Duration::from_secs(30),
            "{took:?}"
        );
    }

    #[test]
    fn a_script_past_its_limit_is_killed_with_what_it_started() {
        let temp = tempfile::tempdir().unwrap();
        let started = std::time::Instant::now();
        let result = run(
            "sleep 60\n",
            None,
            temp.path(),
            &BTreeMap::new(),
            &[],
            temp.path(),
            Some(stop(200)),
        )
        .unwrap();
        assert!(result.killed && !result.success);
        assert!(started.elapsed() < Duration::from_secs(30));

        // A process the script started in the background dies with it.
        let pidfile = temp.path().join("grandchild.pid");
        let result = run(
            &format!("sleep 60 &\necho $! > '{}'\nwait\n", pidfile.display()),
            None,
            temp.path(),
            &BTreeMap::new(),
            &[],
            temp.path(),
            Some(stop(500)),
        )
        .unwrap();
        assert!(result.killed);
        let pid = std::fs::read_to_string(&pidfile).unwrap();
        let alive = || !exited(&pid);
        let deadline = Instant::now() + Duration::from_secs(5);
        while alive() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!alive(), "the grandchild {pid} outlived the step");

        let result = run(
            "echo done\n",
            None,
            temp.path(),
            &BTreeMap::new(),
            &[],
            temp.path(),
            Some(stop(30_000)),
        )
        .unwrap();
        assert!(!result.killed && result.success, "{}", result.log);
        assert_eq!(result.log, "done\n");
    }

    /// A step that fails to run after starting a process (a bad `GITHUB_OUTPUT` line) hands back
    /// no group, so the process dies with the error.
    #[test]
    fn a_step_that_errors_kills_what_it_started() {
        let temp = tempfile::tempdir().unwrap();
        let pidfile = temp.path().join("left.pid");
        let result = run(
            &format!(
                "sleep 300 >/dev/null 2>&1 &\necho $! > '{}'\necho badline >> \"$GITHUB_OUTPUT\"\n",
                pidfile.display()
            ),
            None,
            temp.path(),
            &BTreeMap::new(),
            &[],
            temp.path(),
            None,
        );
        assert!(
            result.is_err(),
            "a bad GITHUB_OUTPUT line must fail the step"
        );
        let pid = std::fs::read_to_string(&pidfile).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !exited(&pid) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(exited(&pid), "{pid} outlived its step's error");
    }

    #[test]
    fn the_default_shell_stops_at_the_first_failure() {
        let temp = tempfile::tempdir().unwrap();
        let result = run(
            "false\necho after\n",
            None,
            temp.path(),
            &BTreeMap::new(),
            &[],
            temp.path(),
            None,
        )
        .unwrap();
        assert!(!result.success);
        assert!(!result.log.contains("after"));
    }
}
