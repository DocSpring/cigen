//! What a command may do with what a pipe hands it, and a checksum check's checklist (#620).

use super::command::Context;
use super::lex::{Redirect, Word};
use super::why::Why;
use super::{Parser, Refusal, expansions, programs, unwrap};

impl Parser<'_> {
    /// Refuses a checksum check of a checklist cigen can't follow, and a command after a pipe
    /// that may run what it reads. What a pipe carries is text cigen doesn't see, and a command
    /// may run it (`| sh`, `| xargs sh`): only one that reads without running anything may take
    /// it, run itself or through a wrapper (`| sudo tee /etc/apt/apt-mirrors.txt`), or a
    /// `filter` the step proves reads only (`inline::proven_filter`).
    pub(super) fn check_piped(
        &self,
        name: &str,
        rest: &[Word],
        redirects: &[Redirect],
        context: Context,
        filter: bool,
        at: usize,
    ) -> Result<(), Refusal> {
        // Only a pipe hands a check its checklist: `!` doesn't (`! sha256sum -c < FILE`).
        let piped = matches!(context, Context::Piped { .. });
        super::checksums::check(name, rest, redirects, piped, at)?;
        let reads = filter
            || programs::reads_piped(name, rest)
            || (self.piped_checklist && super::proven::checks_sums(name, rest, redirects))
            || unwrap::unwrapped(name, rest)
                .is_some_and(|(program, _)| expansions::reads_without_running(program));
        match piped && !reads {
            true if self.piped_download && runs_text(name, rest) => Err((Why::DownloadRuns, at)),
            true => Err((Why::PipeRuns, at)),
            false => Ok(()),
        }
    }
}

/// The shells and interpreters that run the text a pipe hands them (`curl … | sh`, `| sudo
/// bash`, `| python3 -`): a download piped into one runs whatever the server sent (#926).
pub(super) const RUN_TEXT: [&str; 12] = [
    "sh", "bash", "dash", "zsh", "ksh", "fish", "python", "python3", "node", "perl", "ruby", "pwsh",
];

/// Whether `name`, with any wrapper (`sudo`, `env`) taken off, runs the text a pipe hands it.
fn runs_text(name: &str, rest: &[Word]) -> bool {
    let program = unwrap::unwrapped(name, rest).map_or(unwrap::base(name), |(program, _)| program);
    RUN_TEXT.contains(&program)
}
