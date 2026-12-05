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
    /// It was still running when its time limit ran out, and was killed.
    pub killed: bool,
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

/// Runs `script`. With a `limit`, a script still running when it runs out is killed, with every
/// process it started.
pub fn run(
    script: &str,
    shell: Option<&str>,
    cwd: &Path,
    env: &BTreeMap<String, String>,
    extra_path: &[String],
    temp: &Path,
    limit: Option<Duration>,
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
    let (status, killed) = match limit {
        None => (child.wait()?, false),
        Some(limit) => wait_within(&mut child, limit)?,
    };

    let mut log = String::from_utf8_lossy(&std::fs::read(&stdout_path)?).into_owned();
    log.push_str(&String::from_utf8_lossy(&std::fs::read(&stderr_path)?));
    Ok(ShellResult {
        killed,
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
}

/// Waits up to `limit` for `child`, then kills it and the processes it started. True when it
/// was killed.
fn wait_within(
    child: &mut std::process::Child,
    limit: Duration,
) -> Result<(std::process::ExitStatus, bool)> {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait()? {
            return Ok((status, false));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // Its process group, so a `sleep` it started dies with it.
    #[cfg(unix)]
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .status();
    let _ = child.kill();
    Ok((child.wait()?, true))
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
mod tests {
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
            Some(Duration::from_millis(200)),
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
            Some(Duration::from_millis(500)),
        )
        .unwrap();
        assert!(result.killed);
        let pid = std::fs::read_to_string(&pidfile).unwrap();
        let alive = || {
            Command::new("kill")
                .args(["-0", pid.trim()])
                .status()
                .unwrap()
                .success()
        };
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
            Some(Duration::from_secs(30)),
        )
        .unwrap();
        assert!(!result.killed && result.success, "{}", result.log);
        assert_eq!(result.log, "done\n");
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
