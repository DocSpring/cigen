//! The runner a job asks for. mockci runs every job on its own host; the label only changes
//! what the job is told and which shell a step gets.
use crate::workflow::Job;

impl Job {
    /// `runner.os` and `RUNNER_OS` for the job's runner label: `Windows` for `windows-*`,
    /// `macOS` for `macos-*`, otherwise `Linux`.
    pub fn runner_os(&self) -> &'static str {
        let label = self.runs_on.trim().to_ascii_lowercase();
        if label.starts_with("windows") {
            "Windows"
        } else if label.starts_with("macos") {
            "macOS"
        } else {
            "Linux"
        }
    }
}

impl crate::sim::Simulator {
    /// The job with its `runs-on` expression evaluated from `github` and `vars` (and empty
    /// `inputs`), as GitHub evaluates it before the job starts, so `runner.os` follows a
    /// repository variable, or the variable of the environment the job names. `None` for a
    /// literal label, or for an expression mockci can't evaluate here (one reading `matrix` or
    /// `needs`), which stays as written and counts as Linux.
    pub(crate) fn resolve_runs_on(&self, job: &Job, github: &crate::expr::Value) -> Option<Job> {
        use crate::expr::{Scope, Status, Value, interpolate};
        if !job.runs_on.contains("${{") {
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
        interpolate(&job.runs_on, &scope).ok().map(|label| Job {
            runs_on: label,
            ..job.clone()
        })
    }
}
