//! Logs a step writes under `$RUNNER_TEMP` and reads back (Immich's retry loop: `docker compose
//! up … | tee "$RUNNER_TEMP/up.log"`, then `grep -q toomanyrequests "$RUNNER_TEMP/up.log"`). A
//! reader (`proven::READERS`) may read such a file only after this step emptied it and wrote what
//! its own commands print. A file an earlier step, an action, a cache or an artifact left there may
//! hold anything, and so may a download, so none counts: what the job does would depend on
//! content its inputs don't hold.

use super::Parser;
use super::lex::{Redirect, Word};
use super::proven::temporary_name;

impl Parser<'_> {
    /// Notes what the command `program` with `args` and `redirects` does to the step's logs:
    /// a write that empties one, of what isn't a download, adds it; a download into one takes it
    /// away. Any other command that names a file the step wrote, a reader aside, is refused
    /// (`RunsWritten`), so nothing else can change one.
    pub(super) fn note_logs(&mut self, program: &str, args: &[Word], redirects: &[Redirect]) {
        let tee = program == "tee";
        let download = self.writes_download(Some(program), args);
        let appends = tee && args.iter().any(|word| appends(&word.text));
        let tee_targets = (args.iter())
            .filter(|_| tee)
            .filter(|word| !word.text.starts_with('-'))
            .map(|word| (word, !appends));
        let targets = (redirects.iter())
            .filter(|redirect| redirect.writes)
            .map(|redirect| (&redirect.target, redirect.truncates))
            .chain(tee_targets);
        for (target, empties) in targets.collect::<Vec<_>>() {
            let Some(name) = temporary_name(target) else {
                continue;
            };
            if download {
                self.logs.retain(|log| *log != name);
            } else if empties && !self.logs.contains(&name) {
                self.logs.push(name);
            }
        }
    }
}

/// Whether `tee`'s option `text` appends (`-a`, `--append`, `-ai`).
fn appends(text: &str) -> bool {
    text == "--append" || (text.starts_with('-') && !text.starts_with("--") && text.contains('a'))
}
