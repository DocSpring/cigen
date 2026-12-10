//! Text from the project's own files, which a step may write into `/etc/hosts` or apt's pin
//! priorities without the job always running (#602): `cat ci/hosts | sudo tee -a /etc/hosts`.
//! cigen hashes those files, so what they leave can't differ between runs with the same hash, but
//! only when the text is theirs alone (#602's third review): `cat` names only literal project
//! files, with no `-` and nothing after `--` but file names, no redirection that reads and no pipe
//! into it, and no earlier command or step of the job wrote any of them (`curl -o ci/hosts …`);
//! `tee` takes it straight from that `cat`, with no redirection that reads.

use super::Parser;
use super::lex::{Redirect, Word};

impl Parser<'_> {
    /// Whether `name` with `args` and `redirects` prints only the text of files the project holds,
    /// named literally (`cat ci/hosts`): text cigen hashes, though it doesn't read it.
    pub(super) fn reads_project_text(
        &self,
        name: &str,
        args: &[Word],
        redirects: &[Redirect],
    ) -> bool {
        if name != "cat" || self.after_bar || redirects.iter().any(|redirect| redirect.reads) {
            return false;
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
        !files.is_empty()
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
            })
    }

    /// Whether `tee` with `redirects` reads only what a `cat` of project text printed into the
    /// pipe ([`Parser::reads_project_text`]): a redirection that reads replaces the pipe.
    pub(super) fn tee_reads_seen(&self, redirects: &[Redirect]) -> bool {
        self.piped_seen && !redirects.iter().any(|redirect| redirect.reads)
    }
}
