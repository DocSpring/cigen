//! Runs one CircleCI job: its environment, its steps in order with `when:`, `BASH_ENV`, and
//! `circleci step halt`.

use super::params::Expanded;
use super::steps;
use crate::event::Event;
use crate::report::{JobReport, Outcome, StepReport};
use crate::sim::Simulator;
use crate::yaml::{check_keys, optional_scalar, string_map};
use anyhow::{Context, Result, bail};
use serde_yaml::Value as Yaml;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What `continuation/continue` or `continuation/finish` handed to CircleCI.
#[derive(Debug, Clone)]
pub struct Continued {
    /// The config to continue with; `None` after `finish`.
    pub config: Option<String>,
    pub parameters: serde_json::Map<String, serde_json::Value>,
}

pub struct JobRun<'a> {
    pub sim: &'a Simulator,
    pub event: &'a Event,
    pub job_row: i64,
    pub branch: String,
    pub home: PathBuf,
    pub working_directory: PathBuf,
    /// mockci's own files for the job: step scripts, `BASH_ENV`.
    pub temp: PathBuf,
    /// The job's own `/tmp`, which steps reach through `TMPDIR`; cache paths and checksums
    /// under `/tmp/` resolve here.
    pub tmp: PathBuf,
    /// Commands on `PATH` that stand in for CircleCI's own (`circleci step halt`).
    pub bin: PathBuf,
    pub env: BTreeMap<String, String>,
    /// Set in a setup workflow: where a continuation is recorded.
    pub continuation: Option<&'a mut Option<Continued>>,
}

pub struct StepResult {
    pub outcome: Outcome,
    pub log: String,
}

impl StepResult {
    pub fn ok(log: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::Success,
            log: log.into(),
        }
    }

    pub fn failed(log: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::Failure,
            log: log.into(),
        }
    }
}

impl JobRun<'_> {
    pub fn bash_env(&self) -> PathBuf {
        self.temp.join("bash_env")
    }

    fn halt_marker(&self) -> PathBuf {
        self.temp.join("halted")
    }

    /// Creates the job's directories, its `BASH_ENV` file and the fake `circleci` command.
    pub fn prepare(&self) -> Result<()> {
        for dir in [
            &self.home,
            &self.working_directory,
            &self.temp,
            &self.tmp,
            &self.bin,
        ] {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(self.bash_env(), "")?;
        let halt = self.halt_marker();
        let script = format!(
            "#!/bin/sh\nif [ \"$1 $2\" = \"step halt\" ] && [ $# -eq 2 ]; then\n  : > '{}'\n  exit 0\nfi\necho \"mockci models only 'circleci step halt', not 'circleci $*'\" >&2\nexit 1\n",
            halt.display()
        );
        let path = self.bin.join("circleci");
        std::fs::write(&path, script)?;
        let mut permissions = std::fs::metadata(&path)?.permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
        std::fs::set_permissions(&path, permissions)?;
        Ok(())
    }

    /// Runs the steps and reports the job. A failed step fails the job; later steps run only
    /// if their `when` allows it.
    pub fn run(&mut self, name: &str, steps: &[Expanded]) -> Result<JobReport> {
        self.prepare()?;
        let mut failed = false;
        let mut reports = Vec::new();
        for (index, step) in steps.iter().enumerate() {
            let when = steps::when(step)?;
            let runs = match when.as_str() {
                "on_success" => !failed,
                "always" => true,
                "on_fail" => failed,
                other => bail!("step `when: {other}` isn't on_success, on_fail or always"),
            };
            if !runs {
                continue;
            }
            let (step_name, result) = steps::execute(self, step, index).with_context(|| {
                format!("in step {} (`{}`) of job `{name}`", index + 1, step.kind)
            })?;
            failed |= result.outcome == Outcome::Failure;
            reports.push(StepReport {
                name: step_name,
                id: None,
                outcome: result.outcome,
                conclusion: result.outcome,
                log: result.log,
            });
            if self.halt_marker().exists() {
                break;
            }
        }
        Ok(JobReport {
            id: name.to_string(),
            result: if failed {
                Outcome::Failure
            } else {
                Outcome::Success
            },
            steps: reports,
            outputs: BTreeMap::new(),
            cache_events: self.sim.db.cache_events(self.job_row)?,
        })
    }

    /// Runs a `run` step.
    pub fn run_step(&self, body: &Yaml, index: usize) -> Result<(String, StepResult)> {
        let (command, settings) = match body {
            Yaml::String(command) => (command.clone(), serde_yaml::Mapping::new()),
            Yaml::Mapping(map) => {
                check_keys(
                    map,
                    &[
                        "name",
                        "command",
                        "shell",
                        "environment",
                        "working_directory",
                        "when",
                        "no_output_timeout",
                    ],
                    "run step",
                )?;
                let command =
                    optional_scalar(map, "command")?.context("a `run` step needs `command`")?;
                (command, map.clone())
            }
            other => bail!("`run` takes a command or a mapping, found {other:?}"),
        };
        let name = optional_scalar(&settings, "name")?.unwrap_or_else(|| {
            command
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("")
                .to_string()
        });
        let shell =
            optional_scalar(&settings, "shell")?.unwrap_or_else(|| "/bin/bash -eo pipefail".into());
        let cwd = match optional_scalar(&settings, "working_directory")? {
            Some(dir) => self.resolve_dir(&dir)?,
            None => self.working_directory.clone(),
        };
        std::fs::create_dir_all(&cwd)?;
        let script = self.temp.join(format!("step-{index}.sh"));
        std::fs::write(&script, &command)?;
        let mut argv: Vec<String> = shell.split_whitespace().map(str::to_string).collect();
        argv.push(script.to_string_lossy().into_owned());
        let mut env = self.env.clone();
        env.extend(string_map(&settings, "environment")?);
        let output = self
            .command(&argv, &cwd, &env)
            .output()
            .with_context(|| format!("starting `{shell}`"))?;
        let mut log = String::from_utf8_lossy(&output.stdout).into_owned();
        log.push_str(&String::from_utf8_lossy(&output.stderr));
        let result = if output.status.success() {
            StepResult::ok(log)
        } else {
            StepResult::failed(format!(
                "{log}Exited with code {}",
                output.status.code().unwrap_or(-1)
            ))
        };
        Ok((name, result))
    }

    fn command(&self, argv: &[String], cwd: &Path, env: &BTreeMap<String, String>) -> Command {
        let mut path = Vec::new();
        if self.sim.bin_dir.is_dir() {
            path.push(self.sim.bin_dir.to_string_lossy().into_owned());
        }
        path.push(self.bin.to_string_lossy().into_owned());
        path.push(std::env::var("PATH").unwrap_or_default());
        let mut command = Command::new(&argv[0]);
        command.args(&argv[1..]).current_dir(cwd).env_clear();
        for name in ["LANG", "USER"] {
            if let Ok(value) = std::env::var(name) {
                command.env(name, value);
            }
        }
        command
            .envs(env)
            .env("HOME", &self.home)
            .env("PATH", path.join(":"))
            .env("TMPDIR", &self.tmp)
            .env("BASH_ENV", self.bash_env());
        command
    }

    /// A directory as a step names it: `~/x` under the job's home, `/tmp/x` in its own `/tmp`,
    /// `x` under the working directory. Other absolute paths would reach the host, so they're
    /// errors.
    pub fn resolve_dir(&self, dir: &str) -> Result<PathBuf> {
        if let Some(rest) = dir.strip_prefix("~/") {
            return Ok(self.home.join(rest));
        }
        if dir == "~" {
            return Ok(self.home.clone());
        }
        if let Some(rest) = dir.strip_prefix("/tmp/") {
            return Ok(self.tmp.join(rest));
        }
        if dir.starts_with('/') {
            bail!(
                "mockci runs steps on the host, so it can't use the absolute directory `{dir}`: use `~/...` or `/tmp/...`"
            );
        }
        Ok(self.working_directory.join(dir))
    }
}
