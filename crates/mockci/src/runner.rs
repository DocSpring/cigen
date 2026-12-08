//! The runner a job asks for. mockci runs every job on its own host; the label only changes
//! what the job is told and which shell a step gets.
use crate::workflow::Job;

impl Job {
    /// `runner.os` and `RUNNER_OS` for the job's runner labels: `Windows` when one is
    /// `windows-*` (a self-hosted runner's `Windows` label included), `macOS` for `macos-*` or
    /// `xcode-*`, otherwise `Linux`.
    pub fn runner_os(&self) -> &'static str {
        let has = |prefix: &str| {
            self.runs_on
                .iter()
                .any(|label| label.trim().to_ascii_lowercase().starts_with(prefix))
        };
        if has("windows") {
            "Windows"
        } else if has("macos") || has("xcode-") {
            "macOS"
        } else {
            "Linux"
        }
    }

    /// `runner.arch` and `RUNNER_ARCH` for the job's runner labels, as GitHub's hosted runners
    /// name them: `ARM64` for a `-arm` label (`ubuntu-24.04-arm`), a macOS label from 14 on
    /// (`macos-latest`, `xcode-*`; not `macos-13`, a `-large` or an `-intel` one), or a
    /// self-hosted runner's `ARM64` label; otherwise `X64`. mockci runs the job on its own host
    /// either way.
    pub fn runner_arch(&self) -> &'static str {
        let arm = self.runs_on.iter().any(|label| {
            let label = label.trim().to_ascii_lowercase();
            let apple = label
                .strip_prefix("macos-")
                .or_else(|| label.strip_prefix("xcode-"));
            label.ends_with("-arm")
                || label == "arm64"
                || apple.is_some_and(|rest| {
                    rest != "13"
                        && !rest.starts_with("13-")
                        && !rest.ends_with("-large")
                        && !rest.ends_with("-intel")
                })
        });
        if arm { "ARM64" } else { "X64" }
    }
}

impl crate::sim::Simulator {
    /// The job with the expressions in its `runs-on` labels evaluated from `github`, `vars` and
    /// `matrix` (a matrix entry's values, else empty; `inputs` empty), as GitHub evaluates it
    /// before the job starts, so `runner.os` follows a repository variable, the variable of the
    /// environment the job names, or the entry's `matrix.os`. `None` for a literal label, or for
    /// an expression mockci can't evaluate here (one reading `needs`), which stays as written and
    /// counts as Linux.
    pub(crate) fn resolve_runs_on(
        &self,
        job: &Job,
        github: &crate::expr::Value,
        matrix: &crate::expr::Value,
    ) -> Option<Job> {
        use crate::expr::{Scope, Status, Value, interpolate};
        if !job.runs_on.iter().any(|label| label.contains("${{")) {
            return None;
        }
        let scope = |vars: Value| Scope {
            contexts: Value::object([
                ("github", github.clone()),
                ("matrix", matrix.clone()),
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
