//! The simulator: a repository, a cache service, an artifact store, a clock and a SQLite
//! record that outlive single runs, so a test can run a workflow, change the repository or
//! the clock, and run it again.

use crate::db::Db;
use crate::event::Event;
use crate::expr::Value;
use crate::interrupt::{Interrupt, Interruption};
use crate::oidc::OidcProvider;
use crate::report::{Outcome, RunOrigin, RunReport};
use crate::workflow::{self, Workflow};
use anyhow::{Context, Result};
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
    /// The repository's variables (`vars.*`), which every run sees, a fork's pull request's
    /// included.
    pub(crate) vars: BTreeMap<String, String>,
    /// Each environment's secrets, by environment name: a job that names the environment sees
    /// them in place of repository secrets of the same name.
    pub(crate) environment_secrets: BTreeMap<String, BTreeMap<String, String>>,
    /// Each environment's variables, by environment name: a job that names the environment sees
    /// them in `vars` in place of repository variables of the same name.
    pub(crate) environment_vars: BTreeMap<String, BTreeMap<String, String>>,
    /// Each environment's deployment branches, by environment name: a job on any other ref is
    /// refused. An environment without them takes every ref.
    pub(crate) environment_branches: BTreeMap<String, Vec<String>>,
    /// Commands on every step's `PATH`, like tools installed in a runner image.
    pub(crate) bin_dir: PathBuf,
    /// Environment variables set on the runner itself, visible to every step.
    pub(crate) runner_env: BTreeMap<String, String>,
    /// Issues OIDC token requests to jobs with `id-token: write`.
    pub(crate) oidc: Option<Box<dyn OidcProvider>>,
    /// `repository_id` and `repository_owner_id` in OIDC claims.
    pub(crate) repository_ids: (u64, u64),
    /// The CircleCI organization's and project's ids, as CircleCI's OIDC claims carry them.
    pub(crate) circleci_ids: (String, String),
    /// Whether pull requests come from a fork: their jobs get no secrets and no OIDC token.
    pub(crate) fork_pull_requests: bool,
    /// Where the next run is cancelled or times out.
    pub(crate) interrupt: Option<Interrupt>,
    /// `MOCKCI_KEEP`: keep the state directory, and each job's temporary directories in it.
    pub(crate) keep: bool,
    /// How CircleCI pipelines connect to the repository, which decides their trigger values.
    pub(crate) circleci_integration: crate::circleci::CircleciIntegration,
    pub(crate) circleci_schedule_name: String,
    /// The `oidc.circleci.com/ssh-rerun` claim of the named CircleCI jobs' tokens (`None`: left
    /// out). Every other job's says `false`.
    pub(crate) circleci_ssh_rerun: BTreeMap<String, Option<serde_json::Value>>,
    /// One home for every GitHub job of every run, as a self-hosted runner's persistent
    /// `HOME`; `None`: each job gets its own, as on a GitHub-hosted runner.
    pub(crate) shared_home: Option<PathBuf>,
    /// The fake of GitHub's REST API every job's `GITHUB_API_URL` points at.
    pub(crate) api: crate::api::ApiServer,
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
        let repository_ids = (1001, 2002);
        let api =
            crate::api::ApiServer::start(&state.path().join("mockci.sqlite"), repository_ids.0)?;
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
            vars: BTreeMap::new(),
            environment_secrets: BTreeMap::new(),
            environment_vars: BTreeMap::new(),
            environment_branches: BTreeMap::new(),
            bin_dir: state.path().join("bin"),
            runner_env: BTreeMap::new(),
            oidc: None,
            repository_ids,
            circleci_ids: (
                "00000000-0000-4000-8000-00000000000a".into(),
                "00000000-0000-4000-8000-0000000000b1".into(),
            ),
            fork_pull_requests: false,
            interrupt: None,
            keep,
            circleci_integration: Default::default(),
            circleci_schedule_name: crate::circleci::SCHEDULE_NAME.into(),
            circleci_ssh_rerun: BTreeMap::new(),
            shared_home: None,
            api,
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
        crate::write_executable(&path, &format!("#!/bin/sh\n{script}"))?;
        Ok(self)
    }

    /// A repository variable, `vars.<name>` in every job's expressions.
    pub fn var(&mut self, name: &str, value: &str) -> &mut Self {
        self.vars.insert(name.to_string(), value.to_string());
        self
    }

    /// The `vars` context of a job in `environment` (none: the repository's variables), whose
    /// variables replace the repository's of the same name, as on GitHub.
    pub(crate) fn vars_context(&self, environment: Option<&str>) -> Value {
        let mut vars = self.vars.clone();
        if let Some(own) = environment.and_then(|name| self.environment_vars.get(name)) {
            vars.extend(own.clone());
        }
        Value::object(
            vars.into_iter()
                .map(|(name, value)| (name, Value::string(value))),
        )
    }

    /// An environment's variable: a job that names `environment` sees it as `vars.<name>`, in
    /// place of a repository variable of the same name, in its steps and its `runs-on`.
    pub fn environment_var(&mut self, environment: &str, name: &str, value: &str) -> &mut Self {
        self.environment_vars
            .entry(environment.to_string())
            .or_default()
            .insert(name.to_string(), value.to_string());
        self
    }

    pub fn secret(&mut self, name: &str, value: &str) -> &mut Self {
        self.secrets.insert(name.to_string(), value.to_string());
        self
    }

    /// A secret of the environment `environment`. A job whose `environment` names it sees this
    /// value in place of a repository secret of the same name, as on GitHub. Its deployment
    /// branches come from [`Simulator::environment_branches`]; reviewers and wait timers aren't
    /// modelled.
    pub fn environment_secret(&mut self, environment: &str, name: &str, value: &str) -> &mut Self {
        self.environment_secrets
            .entry(environment.to_string())
            .or_default()
            .insert(name.to_string(), value.to_string());
        self
    }

    /// The environment's deployment branches ("Selected branches"): branch-name patterns, where
    /// `*` stops at `/` and `**` doesn't. A job whose run's ref matches none is refused before its
    /// first step and fails, with `deployment: false` too, as on GitHub. A `pull_request` run's
    /// ref (`refs/pull/1/merge`) and a tag never match.
    pub fn environment_branches(&mut self, environment: &str, branches: &[&str]) -> &mut Self {
        self.environment_branches.insert(
            environment.to_string(),
            branches.iter().map(|branch| branch.to_string()).collect(),
        );
        self
    }

    /// A directory of the simulator's own, created on first use and removed with the simulator:
    /// for state a fake tool keeps across runs, such as a fake `rustup`'s `RUSTUP_HOME`, which
    /// would otherwise be the host's (steps get the host's `RUSTUP_HOME`).
    pub fn scratch_dir(&self, name: &str) -> Result<PathBuf> {
        let dir = self._state.path().join("scratch").join(name);
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// Gives every GitHub job of every run one home, as a self-hosted runner whose `HOME`
    /// persists between jobs, and returns it, so a test can leave something there first.
    pub fn shared_home(&mut self) -> Result<PathBuf> {
        let home = self._state.path().join("shared-home");
        std::fs::create_dir_all(&home)?;
        self.shared_home = Some(home.clone());
        Ok(home)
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

    /// Makes pull requests come from a fork, as GitHub runs them for a contributor without write
    /// access: their jobs see no secrets (`secrets.*` is empty) and get no OIDC token request,
    /// even with `id-token: write`. Pushes and other events are unchanged. On CircleCI, as a
    /// project that doesn't pass secrets to fork builds runs them: `CIRCLE_PR_USERNAME` and
    /// `CIRCLE_PR_REPONAME` are set, and the job gets no project environment variables
    /// (`secret`) and no OIDC token.
    pub fn fork_pull_requests(&mut self, fork: bool) -> &mut Self {
        self.fork_pull_requests = fork;
        self
    }

    /// Whether a run of `event` is a fork pull request's.
    pub(crate) fn is_fork_run(&self, event: &crate::Event) -> bool {
        self.fork_pull_requests && matches!(event, crate::Event::PullRequest { .. })
    }

    /// The CircleCI organization's and project's ids (UUIDs), as CircleCI's OIDC claims carry
    /// them.
    pub fn circleci_ids(&mut self, org_id: &str, project_id: &str) -> &mut Self {
        self.circleci_ids = (org_id.to_string(), project_id.to_string());
        self
    }

    /// The `oidc.circleci.com/ssh-rerun` claim the CircleCI job `job`'s token carries: `None`
    /// leaves it out, and anything but `false` is what a rerun with SSH would have. Every job
    /// not named here gets `false`.
    pub fn circleci_ssh_rerun(&mut self, job: &str, claim: Option<serde_json::Value>) -> &mut Self {
        self.circleci_ssh_rerun.insert(job.to_string(), claim);
        self
    }

    /// The claim `job`'s token carries.
    pub(crate) fn ssh_rerun_claim(&self, job: &str) -> Option<serde_json::Value> {
        self.circleci_ssh_rerun
            .get(job)
            .cloned()
            .unwrap_or(Some(serde_json::Value::Bool(false)))
    }

    /// The repository's `repository_id` and `repository_owner_id`, as OIDC claims carry them.
    pub fn repository_ids(&mut self, repository_id: u64, owner_id: u64) -> &mut Self {
        self.repository_ids = (repository_id, owner_id);
        self.api.set_repository_id(repository_id);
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
}

fn git_show(repo: &Path, sha: &str, path: &str) -> Result<String> {
    crate::git::run(&["show", &format!("{sha}:{path}")], repo)
        .with_context(|| format!("reading {path} at {sha}"))
}
