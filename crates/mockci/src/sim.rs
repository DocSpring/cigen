//! The simulator: a repository, a cache service, an artifact store, a clock and a SQLite
//! record that outlive single runs, so a test can run a workflow, change the repository or
//! the clock, and run it again.

use crate::db::Db;
use crate::event::Event;
use crate::graph::{job_order, needs_context};
use crate::interrupt::{Interrupt, Interruption};
use crate::job::{self, JobContext};
use crate::job_if;
use crate::oidc::OidcProvider;
use crate::report::{JobReport, Outcome, RunOrigin, RunReport};
use crate::workflow::{self, Workflow};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

pub struct Simulator {
    pub(crate) repo: PathBuf,
    pub(crate) db: Db,
    pub(crate) cache_dir: PathBuf,
    pub(crate) artifacts_dir: PathBuf,
    pub(crate) runs_dir: PathBuf,
    /// Seconds since the simulation started.
    pub(crate) now: i64,
    pub(crate) default_branch: String,
    /// Files placed in the workspace after checkout, like tools baked into a runner image.
    pub(crate) files: Vec<(String, PathBuf)>,
    pub(crate) stubs: BTreeMap<String, BTreeMap<String, String>>,
    /// Actions that fail after exporting these variables.
    pub(crate) failing_stubs: BTreeMap<String, BTreeMap<String, String>>,
    pub(crate) secrets: BTreeMap<String, String>,
    /// Commands on every step's `PATH`, like tools installed in a runner image.
    pub(crate) bin_dir: PathBuf,
    /// Environment variables set on the runner itself, visible to every step.
    pub(crate) runner_env: BTreeMap<String, String>,
    /// Issues OIDC token requests to jobs with `id-token: write`.
    pub(crate) oidc: Option<Box<dyn OidcProvider>>,
    /// `repository_id` and `repository_owner_id` in OIDC claims.
    pub(crate) repository_ids: (u64, u64),
    /// Where the next run is cancelled or times out.
    pub(crate) interrupt: Option<Interrupt>,
    /// `MOCKCI_KEEP`: keep the state directory, and each job's temporary directories in it.
    pub(crate) keep: bool,
    _state: TempDir,
}

impl Simulator {
    /// A simulator for the git repository at `repo`. Its state lives in a temporary directory,
    /// deleted when the simulator drops, or by the next simulator if this process is killed
    /// first; set `MOCKCI_KEEP=1` to keep it and print where it is.
    pub fn new(repo: impl Into<PathBuf>) -> Result<Self> {
        let keep = std::env::var_os("MOCKCI_KEEP").is_some();
        let state = crate::state::create(keep)?;
        if keep {
            eprintln!("mockci state: {}", state.path().display());
        }
        let db = Db::open(&state.path().join("mockci.sqlite"))?;
        Ok(Self {
            repo: repo.into(),
            db,
            cache_dir: state.path().join("cache"),
            artifacts_dir: state.path().join("artifacts"),
            runs_dir: state.path().join("runs"),
            now: 0,
            default_branch: "main".into(),
            files: Vec::new(),
            stubs: BTreeMap::new(),
            failing_stubs: BTreeMap::new(),
            secrets: BTreeMap::new(),
            bin_dir: state.path().join("bin"),
            runner_env: BTreeMap::new(),
            oidc: None,
            repository_ids: (1001, 2002),
            interrupt: None,
            keep,
            _state: state,
        })
    }

    /// Places `source` at `destination` (relative to the workspace) after every checkout.
    pub fn provide_file(&mut self, destination: &str, source: impl AsRef<Path>) -> &mut Self {
        self.files
            .push((destination.to_string(), source.as_ref().to_path_buf()));
        self
    }

    /// Makes `uses: <name>@...` succeed without doing anything, with these outputs.
    pub fn stub_action<'a>(
        &mut self,
        name: &str,
        outputs: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> &mut Self {
        let outputs = outputs
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        self.stubs.insert(name.to_string(), outputs);
        self
    }

    /// Makes the action `name` fail after exporting `env`, like an action whose setup breaks
    /// halfway (kache-action exports `RUSTC_WRAPPER` before steps that can still fail).
    pub fn stub_failing_action<'a>(
        &mut self,
        name: &str,
        env: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> &mut Self {
        let env = env
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        self.failing_stubs.insert(name.to_string(), env);
        self
    }

    /// Puts a command named `name` first on every step's `PATH`, running `script` with `sh`,
    /// like a tool installed in a runner image (a fake `rustup` that records its arguments).
    pub fn provide_command(&mut self, name: &str, script: &str) -> Result<&mut Self> {
        std::fs::create_dir_all(&self.bin_dir)?;
        let path = self.bin_dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{script}"))?;
        let mut permissions = std::fs::metadata(&path)?.permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
        std::fs::set_permissions(&path, permissions)?;
        Ok(self)
    }

    pub fn secret(&mut self, name: &str, value: &str) -> &mut Self {
        self.secrets.insert(name.to_string(), value.to_string());
        self
    }

    /// Sets an environment variable on the runner, as a self-hosted runner's environment would.
    pub fn runner_env(&mut self, name: &str, value: &str) -> &mut Self {
        self.runner_env.insert(name.to_string(), value.to_string());
        self
    }

    /// Gives jobs with `id-token: write` OIDC token requests from `provider`.
    pub fn oidc_provider(&mut self, provider: impl OidcProvider + 'static) -> &mut Self {
        self.oidc = Some(Box::new(provider));
        self
    }

    /// The repository's `repository_id` and `repository_owner_id`, as OIDC claims carry them.
    pub fn repository_ids(&mut self, repository_id: u64, owner_id: u64) -> &mut Self {
        self.repository_ids = (repository_id, owner_id);
        self
    }

    /// Cancels the next run (or re-run) when job `job` reaches the step named `step`, as
    /// someone pressing "Cancel workflow" would. That step stops, the job's later steps run only
    /// if their `if` holds with `cancelled()` true, and the job ends `cancelled`. Jobs that
    /// haven't started run only if their `if` holds with `cancelled()` true (`always()`,
    /// `cancelled()`); every other one ends `cancelled` without running. Jobs that already
    /// finished keep their results. Observed on GitHub: see MOCK_CI.md. It applies to the next
    /// run only.
    pub fn cancel_during(&mut self, job: &str, step: &str) -> &mut Self {
        self.interrupt(job, step, Interruption::Cancel)
    }

    /// Times the next run (or re-run) out when job `job` reaches the step named `step`: the
    /// step's own `timeout-minutes` runs out if it has one, else the job's, and the run fails
    /// if neither sets one. A step that times out fails (`continue-on-error` applies). A job that
    /// times out ends `cancelled`, its later steps running only with `always()` or `cancelled()`,
    /// but the run isn't cancelled: jobs that need it are skipped unless their `if` has
    /// `always()` or `!cancelled()`, and the run concludes `failure`. Observed on GitHub: see
    /// MOCK_CI.md.
    pub fn time_out_during(&mut self, job: &str, step: &str) -> &mut Self {
        self.interrupt(job, step, Interruption::TimeOut)
    }

    fn interrupt(&mut self, job: &str, step: &str, kind: Interruption) -> &mut Self {
        self.interrupt = Some(Interrupt {
            job: job.to_string(),
            step: step.to_string(),
            kind,
        });
        self
    }

    pub fn advance_days(&mut self, days: i64) -> &mut Self {
        self.now += days * 24 * 60 * 60;
        self
    }

    /// Runs the workflow at `workflow_path` as it is at the event's commit.
    pub fn run(&mut self, workflow_path: &str, event: &Event) -> Result<RunReport> {
        let workflow = self.workflow_at(workflow_path, event)?;
        let run_id = self.db.start_run(
            workflow_path,
            event.name(),
            &event.git_ref(),
            event.sha(),
            self.now,
        )?;
        let origin = RunOrigin {
            workflow: workflow_path.to_string(),
            event: event.clone(),
        };
        if !event.triggers(&workflow.on)? {
            self.db.finish_run(run_id, "not-triggered")?;
            return Ok(RunReport {
                run_id,
                attempt: 1,
                triggered: false,
                conclusion: Outcome::Skipped,
                jobs: BTreeMap::new(),
                origin: Some(origin),
            });
        }
        self.run_attempt(&workflow, origin, run_id, 1, &BTreeMap::new())
    }

    /// The workflow file at the event's commit.
    pub(crate) fn workflow_at(&self, workflow_path: &str, event: &Event) -> Result<Workflow> {
        let text = git_show(&self.repo, event.sha(), workflow_path)?;
        workflow::parse(&text).with_context(|| format!("in {workflow_path}"))
    }

    /// Runs one attempt of a triggered run. Jobs in `kept` aren't run again: their results and
    /// outputs carry over, as for the jobs a "re-run failed jobs" leaves alone.
    pub(crate) fn run_attempt(
        &mut self,
        workflow: &Workflow,
        origin: RunOrigin,
        run_id: i64,
        attempt: u32,
        kept: &BTreeMap<String, JobReport>,
    ) -> Result<RunReport> {
        let event = &origin.event;
        if let Some(job) = workflow.jobs.values().find(|job| job.has_matrix) {
            bail!("job `{}` uses a matrix, which mockci can't run yet", job.id);
        }
        let mut reports: BTreeMap<String, JobReport> = BTreeMap::new();
        let github = event.github_context("", run_id, attempt);
        let interrupt = self.interrupt.take();
        if let Some(interrupt) = interrupt
            .as_ref()
            .filter(|i| i.kind == Interruption::TimeOut)
        {
            interrupt.check_timeout(workflow)?;
        }
        // The run was cancelled.
        let mut cancelled = false;
        let mut interrupted = false;
        for id in job_order(workflow)? {
            if let Some(report) = kept.get(&id) {
                reports.insert(id, report.clone());
                continue;
            }
            let job = &workflow.jobs[&id];
            let needs = needs_context(&job.needs, &reports);
            let job_row = self.db.start_job(run_id, attempt, &id)?;
            let report = if job_if::should_run(workflow, job, &needs, &reports, &github, cancelled)?
            {
                let ctx = JobContext {
                    sim: self,
                    event,
                    workflow_path: &origin.workflow,
                    run_id,
                    attempt,
                    job_row,
                    workspace: self
                        .runs_dir
                        .join(format!("{run_id}-{attempt}"))
                        .join(&id)
                        .join("workspace"),
                    temp: self
                        .runs_dir
                        .join(format!("{run_id}-{attempt}"))
                        .join(&id)
                        .join("temp"),
                    home: self
                        .runs_dir
                        .join(format!("{run_id}-{attempt}"))
                        .join(&id)
                        .join("home"),
                    interrupt: interrupt
                        .as_ref()
                        .filter(|interrupt| interrupt.job == id && !cancelled)
                        .map(|interrupt| (interrupt.step.as_str(), interrupt.kind)),
                };
                job::run(&ctx, workflow, job, &needs)?
            } else {
                JobReport {
                    id: id.clone(),
                    name: job.check_name(),
                    // Once the run is cancelled, a job that doesn't run is cancelled, not skipped.
                    result: if cancelled {
                        Outcome::Cancelled
                    } else {
                        Outcome::Skipped
                    },
                    steps: Vec::new(),
                    outputs: BTreeMap::new(),
                    cache_events: Vec::new(),
                }
            };
            for (position, step) in report.steps.iter().enumerate() {
                self.db.record_step(
                    job_row,
                    position,
                    &step.name,
                    step.outcome.as_str(),
                    step.conclusion.as_str(),
                    &step.log,
                )?;
            }
            self.db
                .finish_job(job_row, report.check_conclusion().as_str())?;
            if let Some(interrupt) = interrupt.as_ref().filter(|i| i.job == id) {
                let stopped = report.steps.iter().any(|step| {
                    step.name == interrupt.step
                        && matches!(step.outcome, Outcome::Cancelled | Outcome::Failure)
                });
                if stopped && !interrupted {
                    interrupted = true;
                    cancelled = interrupt.kind == Interruption::Cancel;
                }
            }
            reports.insert(id, report);
        }
        if let Some(interrupt) = interrupt.filter(|_| !interrupted) {
            bail!(
                "the run was to be interrupted at step `{}` of job `{}`, which never ran",
                interrupt.step,
                interrupt.job
            );
        }
        // A job that timed out is `cancelled`, and fails the run as a failure does.
        let conclusion = if cancelled {
            Outcome::Cancelled
        } else if reports
            .values()
            .any(|job| matches!(job.result, Outcome::Failure | Outcome::Cancelled))
        {
            Outcome::Failure
        } else {
            Outcome::Success
        };
        self.db.finish_run(run_id, conclusion.as_str())?;
        Ok(RunReport {
            run_id,
            attempt,
            triggered: true,
            conclusion,
            jobs: reports,
            origin: Some(origin),
        })
    }
}

fn git_show(repo: &Path, sha: &str, path: &str) -> Result<String> {
    crate::git::run(&["show", &format!("{sha}:{path}")], repo)
        .with_context(|| format!("reading {path} at {sha}"))
}
