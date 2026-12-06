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
