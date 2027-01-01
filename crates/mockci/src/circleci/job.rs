//! Runs one CircleCI job: its environment, its steps in order with `when:`, `BASH_ENV`, and
//! the `circleci` command (`cli.rs`).

use super::params::Expanded;
use super::paths::JobDirs;
use super::steps;
use crate::event::Event;
use crate::job_env::GrantGuard;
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

/// A setup job's continuation: what the trigger set, and what `continue` or `finish` handed over.
#[derive(Debug, Default)]
pub struct ContinuationSlot {
    /// The pipeline parameters the trigger set to a value other than the setup config's default.
    /// CircleCI passes them on to the continued pipeline itself, and its continue API refuses
    /// one passed again ("Conflicting pipeline parameters.").
    pub set_by_trigger: std::collections::BTreeSet<String>,
    pub continued: Option<Continued>,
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
    /// Where this job's `persist_to_workspace` layer goes.
    pub workspace: PathBuf,
    /// The layers of the jobs upstream of it, oldest first, for `attach_workspace`.
    pub upstream: Vec<super::workspace::Layer>,
    /// Commands on `PATH` that stand in for CircleCI's own (`circleci`, `cli.rs`).
    pub bin: PathBuf,
    pub env: BTreeMap<String, String>,
    /// What `{{ .Environment.X }}` sees: CircleCI's own variables and the project's, not the
    /// job's or the image's `environment:`.
    pub template_env: BTreeMap<String, String>,
    /// Set in a setup workflow: where a continuation is recorded.
    pub continuation: Option<&'a mut ContinuationSlot>,
    /// When the job started, on the host's clock.
    pub started: std::time::SystemTime,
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

impl<'a> JobRun<'a> {
    pub fn bash_env(&self) -> PathBuf {
        self.temp.join("bash_env")
    }

    fn halt_marker(&self) -> PathBuf {
        self.temp.join("halted")
    }

    /// Creates the job's directories, its `BASH_ENV` file and the fake `circleci` command, and
    /// returns the guard of the job's OIDC grant, if it has one (not in a fork build).
    pub fn prepare(&self) -> Result<GrantGuard<'a>> {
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
        let sim: &'a Simulator = self.sim;
        let grant = match (&sim.oidc, sim.is_fork_run(self.event)) {
            (Some(provider), false) => {
                // From the simulator, never the job's environment, which its config can set.
                let claims = super::cli::claims(
                    sim,
                    self.event,
                    &sim.circleci_repo_name(),
                    (
                        self.env.get("CIRCLE_JOB").map_or("", String::as_str),
                        self.job_row,
                    ),
                );
                provider
                    .grant_circleci(&claims)
                    .map(|grant| (provider.as_ref(), grant))
            }
            _ => None,
        };
        super::cli::write(
            &self.bin.join("circleci"),
            &self.halt_marker(),
            &sim.circleci_ids.0,
            grant.as_ref().map(|(_, grant)| grant),
        )?;
        super::cli::write_agent(&self.bin.join("circleci-agent"), &self.halt_marker())?;
        Ok(match grant {
            Some((provider, grant)) => GrantGuard::new(provider, grant),
            None => GrantGuard::none(),
        })
    }

    /// Runs the steps and reports the job. A failed step fails the job; later steps run only
    /// if their `when` allows it.
    pub fn run(&mut self, name: &str, steps: &[Expanded]) -> Result<JobReport> {
        let _temp =
            crate::state::JobTemp::new([self.temp.clone(), self.tmp.clone()], self.sim.keep);
        let _grant = self.prepare()?;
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
                action: None,
            });
            if self.halt_marker().exists() {
                break;
            }
        }
        Ok(JobReport {
            id: name.to_string(),
            name: name.to_string(),
            result: if failed {
                Outcome::Failure
            } else {
                Outcome::Success
            },
            steps: reports,
            outputs: BTreeMap::new(),
            cache_events: self.sim.db.cache_events(self.job_row)?,
            environment: None,
            image: None,
            error: None,
            entries: Vec::new(),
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
            Some(dir) => self.dirs().resolve(&dir, "the step's working_directory")?,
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
        // `TMPDIR` comes first, so a job's `environment` can move it, as on CircleCI (a macOS
        // executor sets its own). `MOCKCI_TMP` stays the job's `/tmp`, for a step that must write
        // where `/tmp/...` in a `checksum`, cache or workspace path reads.
        command
            .env("TMPDIR", &self.tmp)
            .envs(env)
            .env("HOME", &self.home)
            .env("PATH", path.join(":"))
            .env("MOCKCI_TMP", &self.tmp)
            .env("BASH_ENV", self.bash_env());
        command
    }

    pub fn dirs(&self) -> JobDirs<'_> {
        JobDirs {
            home: &self.home,
            tmp: &self.tmp,
            working_directory: &self.working_directory,
        }
    }
}
