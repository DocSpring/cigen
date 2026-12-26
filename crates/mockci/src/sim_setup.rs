//! How a test sets the simulator up: files and commands on the runner, stubbed actions,
//! variables and secrets, environments, OIDC, repository ids, interruptions and the clock.

use crate::expr::Value;
use crate::interrupt::{Interrupt, Interruption};
use crate::oidc::OidcProvider;
use crate::sim::Simulator;
use anyhow::Result;
use std::path::{Path, PathBuf};

impl Simulator {
    /// The repository's default token permissions (restricted unless a test says otherwise).
    pub fn default_token_permissions(&mut self, default: crate::TokenDefault) -> &mut Self {
        self.token_default = default;
        self
    }

    /// Places `source` at `destination` (relative to the workspace) after every checkout.
    pub fn provide_file(&mut self, destination: &str, source: impl AsRef<Path>) -> &mut Self {
        self.files
            .push((destination.to_string(), source.as_ref().to_path_buf()));
        self
    }

    /// Places `source` at `destination` after every checkout in the job `job` alone, as a
    /// self-hosted runner that doesn't clean its workspace might leave a file there.
    pub fn provide_file_in(
        &mut self,
        job: &str,
        destination: &str,
        source: impl AsRef<Path>,
    ) -> &mut Self {
        self.job_files.push((
            job.to_string(),
            destination.to_string(),
            source.as_ref().to_path_buf(),
        ));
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
        self.stubs.insert(name.to_ascii_lowercase(), outputs);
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
        self.failing_stubs.insert(name.to_ascii_lowercase(), env);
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

    /// Lands every job on a self-hosted label set that names no architecture
    /// (`[self-hosted, linux]`) on an `arch` machine (`"X64"` or `"ARM64"`; `"X64"` until set),
    /// as a pool that serves both picks one: `runner.arch` and `RUNNER_ARCH` say so.
    pub fn pool_arch(&mut self, arch: &'static str) -> &mut Self {
        assert!(
            matches!(arch, "X64" | "ARM64"),
            "pool_arch takes X64 or ARM64"
        );
        self.pool_arch = arch;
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
        let dir = self.state.path().join("scratch").join(name);
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// Gives every GitHub job of every run one home, as a self-hosted runner whose `HOME`
    /// persists between jobs, and returns it, so a test can leave something there first.
    pub fn shared_home(&mut self) -> Result<PathBuf> {
        let home = self.state.path().join("shared-home");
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

    /// The repository's default branch (`main` unless a test says otherwise): every event's
    /// `github.event.repository.default_branch`, the cache scope every ref falls back to, and the
    /// branch the API looks for workflows on.
    pub fn default_branch(&mut self, branch: &str) -> &mut Self {
        self.default_branch = branch.to_string();
        self.api.set_default_branch(branch);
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
}
