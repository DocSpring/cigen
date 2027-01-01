//! The simulator: a repository, a cache service, an artifact store, a clock and a SQLite
//! record that outlive single runs, so a test can run a workflow, change the repository or
//! the clock, and run it again.

use crate::db::Db;
use crate::event::Event;
use crate::interrupt::Interrupt;
use crate::oidc::OidcProvider;
use crate::report::{Outcome, RunOrigin, RunReport};
use crate::workflow::{self, Workflow};
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The repository's "Workflow permissions" setting: the token a job gets when neither it nor
/// its workflow sets `permissions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenDefault {
    /// GitHub's default for new repositories and organisations: `contents` and `packages` read,
    /// so no `actions: read`.
    Restricted,
    /// Read and write for every scope.
    Permissive,
}

pub struct Simulator {
    pub(crate) repo: PathBuf,
    pub(crate) db: Db,
    pub(crate) cache_dir: PathBuf,
    pub(crate) artifacts_dir: PathBuf,
    pub(crate) runs_dir: PathBuf,
    /// Seconds since the simulation started.
    pub(crate) now: i64,
    pub(crate) default_branch: String,
    /// The architecture of the machine a self-hosted label set without `X64` or `ARM64` lands
    /// on, as a pool of both picks one ([`Simulator::pool_arch`]).
    pub(crate) pool_arch: &'static str,
    /// Files placed in the workspace after checkout, like tools baked into a runner image.
    pub(crate) files: Vec<(String, PathBuf)>,
    /// Files placed after each checkout in one job alone, by job id: what a dirty self-hosted
    /// runner's workspace holds that another runner's doesn't.
    pub(crate) job_files: Vec<(String, String, PathBuf)>,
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
    /// What a job's token may do when no `permissions` block says (the repository's setting).
    pub(crate) token_default: TokenDefault,
    /// In the next run, what happens to the cache or the run's artifacts before a job starts
    /// (`sim_cache.rs`).
    pub(crate) before_job: Option<crate::sim_cache::BeforeJob>,
    /// `MOCKCI_KEEP`: keep the state directory, and each job's temporary directories in it.
    pub(crate) keep: bool,
    /// How CircleCI pipelines connect to the repository, which decides their trigger values.
    pub(crate) circleci_integration: crate::circleci::CircleciIntegration,
    pub(crate) circleci_schedule_name: String,
    /// The CircleCI approvals tests hold: they and every job behind them stay unrun. Every other
    /// approval is approved as the workflow reaches it.
    pub(crate) circleci_held: std::collections::BTreeSet<String>,
    /// The CircleCI contexts a workflow entry can name, with their variables.
    pub(crate) circleci_contexts: BTreeMap<String, BTreeMap<String, String>>,
    /// The cron of the GitHub schedule that starts a `schedule` run (`github.event.schedule`);
    /// `None`: the workflow's first.
    pub(crate) github_schedule: Option<String>,
    /// The `oidc.circleci.com/ssh-rerun` claim of the named CircleCI jobs' tokens (`None`: left
    /// out). Every other job's says `false`.
    pub(crate) circleci_ssh_rerun: BTreeMap<String, Option<serde_json::Value>>,
    /// One home for every GitHub job of every run, as a self-hosted runner's persistent
    /// `HOME`; `None`: each job gets its own, as on a GitHub-hosted runner.
    pub(crate) shared_home: Option<PathBuf>,
    /// The fake of GitHub's REST API every job's `GITHUB_API_URL` points at.
    pub(crate) api: crate::api::ApiServer,
    pub(crate) state: TempDir,
}

impl Simulator {
    /// A simulator for the git repository at `repo`. Its state lives in a temporary directory,
    /// deleted when the simulator drops, or by the next simulator if this process is killed
    /// first; set `MOCKCI_KEEP=1` to keep it and print where it is.
    pub fn new(repo: impl Into<PathBuf>) -> Result<Self> {
        let repo: PathBuf = repo.into();
        let keep = std::env::var_os("MOCKCI_KEEP").is_some();
        let state = crate::state::create(keep)?;
        if keep {
            eprintln!("mockci state: {}", state.path().display());
        }
        let db = Db::open(&state.path().join("mockci.sqlite"))?;
        let repository_ids = (1001, 2002);
        let api = crate::api::ApiServer::start(
            &state.path().join("mockci.sqlite"),
            &repo,
            repository_ids.0,
            "main",
        )?;
        Ok(Self {
            repo,
            db,
            cache_dir: state.path().join("cache"),
            artifacts_dir: state.path().join("artifacts"),
            runs_dir: state.path().join("runs"),
            now: 0,
            default_branch: "main".into(),
            pool_arch: "X64",
            files: Vec::new(),
            job_files: Vec::new(),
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
            token_default: TokenDefault::Restricted,
            before_job: None,
            keep,
            circleci_integration: Default::default(),
            circleci_schedule_name: crate::circleci::SCHEDULE_NAME.into(),
            circleci_held: Default::default(),
            circleci_contexts: BTreeMap::new(),
            github_schedule: None,
            circleci_ssh_rerun: BTreeMap::new(),
            shared_home: None,
            api,
            state,
        })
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
        if self.is_fork_run(event) {
            self.db.mark_fork(run_id)?;
        }
        if event.name() == "schedule"
            && let Some(cron) = &self.github_schedule
            && !crate::github_context::schedules(&workflow.on).contains(cron)
        {
            anyhow::bail!("the workflow has no schedule with cron `{cron}` to start this run");
        }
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
