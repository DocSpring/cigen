//! Text from the project's own files, which a step may write into `/etc/hosts` or apt's pin
//! priorities without the job always running (#602): `cat ci/hosts | sudo tee -a /etc/hosts`.
//! cigen hashes those files, so what they leave can't differ between runs with the same hash, but
//! only when the text is theirs alone (#602's third and fourth reviews):
//!
//! - `cat` names only literal relative files, with no `-` and nothing after `--` but file names,
//!   no redirection that reads or replaces its input, and no pipe into it;
//! - no earlier command or step of the job wrote any of them (`curl -o ci/hosts …`), and every
//!   earlier one is a command whose writes into the project cigen models: no action, module step
//!   or program it doesn't model (`aws s3 sync s3://b/ ci/`, `Parser::opaque`);
//! - each is a file the job's hash reads, which the step walk checks from where the command runs
//!   (`Placed::Text`): one git ignores or doesn't have may be what an earlier step put there;
//! - `tee` takes it straight from that `cat`, with no redirection that reads or replaces its
//!   input. `cat`'s own `2>/dev/null` or `2>&1` leaves its output going down the pipe.

use super::Parser;
use super::expansions::reads_without_running;
use super::lex::{Redirect, Word};

impl Parser<'_> {
    /// The files `name` with `args` and `redirects` prints the text of, when that's all it prints
    /// and they're files the project holds, named literally (`cat ci/hosts`): text cigen hashes,
    /// though it doesn't read it. None for anything else.
    pub(super) fn reads_project_text(
        &self,
        name: &str,
        args: &[Word],
        redirects: &[Redirect],
    ) -> Option<Vec<String>> {
        if name != "cat" || self.after_bar || self.opaque || replaces_input(redirects) {
            return None;
        }
        let mut files = Vec::new();
        let mut ended = false;
        for word in args {
            let text = word.text.as_str();
            if !ended && text == "--" {
                ended = true;
            } else if ended || text == "-" || !text.starts_with('-') {
                files.push(word);
            }
        }
        self.project_files(&files)
    }

    /// The texts of `files` when each is a file the project holds, named literally (no
    /// expansion, glob, absolute path, `-` or `..`), that no earlier command or step wrote, and
    /// no earlier one may have written into the project where cigen can't tell (`opaque`).
    pub(super) fn project_files(&self, files: &[&Word]) -> Option<Vec<String>> {
        let alone = !self.opaque
            && !files.is_empty()
            && files.iter().all(|word| {
                let text = word.text.as_str();
                text != "-"
                    && !word.expands
                    && !word.glob
                    && !word.braced
                    && word.expansions.is_empty()
                    && !text.starts_with(['/', '~', '-'])
                    && !text.split('/').any(|part| part == "..")
                    && !self.names_written(text)
            });
        alone.then(|| files.iter().map(|word| word.text.clone()).collect())
    }

    /// The files whose text `tee` with `redirects` reads, when it reads only what a `cat` of
    /// project text printed into the pipe ([`Parser::reads_project_text`]): a redirection that
    /// reads or replaces its input replaces the pipe (`< file`, `<&3`).
    pub(super) fn tee_reads_seen(&self, redirects: &[Redirect]) -> Option<Vec<String>> {
        (!replaces_input(redirects))
            .then(|| self.piped_seen.clone())
            .flatten()
    }

    /// Notes that the command `program` ran, for [`Parser::reads_project_text`] after it: one
    /// whose writes into the project cigen doesn't model (`wrote`, or one that reads, prints or
    /// changes only what it names) may have put anything in a project file.
    pub(super) fn note_modelled(&mut self, program: &str, wrote: bool) {
        self.opaque |= !wrote && !reads_without_running(program);
    }
}

/// Whether one of `redirects` reads a file or replaces standard input (`< f`, `0< f`, `<&3`).
fn replaces_input(redirects: &[Redirect]) -> bool {
    redirects
        .iter()
        .any(|redirect| redirect.reads || redirect.stdin)
}
