//! The runner a job asks for. mockci runs every job on its own host; the label only changes
//! what the job is told and which shell a step gets.
use crate::workflow::Job;

impl Job {
    /// `runner.os` and `RUNNER_OS` for the job's runner labels: `Windows` when one is
    /// `windows-*` (a self-hosted runner's `Windows` label included), `macOS` for `macos-*`,
    /// otherwise `Linux`.
    pub fn runner_os(&self) -> &'static str {
        let has = |prefix: &str| {
            self.runs_on
                .iter()
                .any(|label| label.trim().to_ascii_lowercase().starts_with(prefix))
        };
        if has("windows") {
            "Windows"
        } else if has("macos") {
            "macOS"
        } else {
            "Linux"
        }
    }
}

impl crate::sim::Simulator {
    /// The job with the expressions in its `runs-on` labels evaluated from `github` and `vars` (and
    /// empty `inputs`), as GitHub evaluates it before the job starts, so `runner.os` follows a
    /// repository variable, or the variable of the environment the job names. `None` for a literal
    /// label, or for an expression mockci can't evaluate here (one reading `matrix` or `needs`),
    /// which stays as written and counts as Linux.
    pub(crate) fn resolve_runs_on(&self, job: &Job, github: &crate::expr::Value) -> Option<Job> {
        use crate::expr::{Scope, Status, Value, interpolate};
        if !job.runs_on.iter().any(|label| label.contains("${{")) {
            return None;
        }
        let scope = |vars: Value| Scope {
            contexts: Value::object([
                ("github", github.clone()),
                ("vars", vars),
                ("inputs", Value::object::<&str>([])),
            ]),
            status: Status::Success,
            cancelled: false,
            workspace: None,
        };
        // The environment's name, from what the job's `if:` sees; `''` names none.
        let environment = job
            .environment
            .as_ref()
            .and_then(|name| interpolate(name, &scope(self.vars_context(None))).ok())
            .filter(|name| !name.is_empty());
        let scope = scope(self.vars_context(environment.as_deref()));
        // Each label evaluated; one mockci can't evaluate leaves the job as written.
        let runs_on = job
            .runs_on
            .iter()
            .map(|label| interpolate(label, &scope).ok())
            .collect::<Option<Vec<_>>>()?;
        Some(Job {
            runs_on,
            ..job.clone()
        })
    }
}
