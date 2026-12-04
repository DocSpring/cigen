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
