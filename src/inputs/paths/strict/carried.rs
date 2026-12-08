//! Files a step writes outside the project, carried into the job's later steps.
//!
//! A log or report in a temporary folder or the home directory (`/tmp/build.log`, `~/out.txt`)
//! is the one write outside the project a step may make with content cigen didn't see
//! (`targets::outside_write`). Nothing reads it unless pointed at it, so a later step that names
//! it, other than to read or print it, is refused as one that runs a file the step wrote is
//! (`sh /tmp/build.log`, `apt-get -c /tmp/build.log`, `APT_CONFIG=/tmp/build.log apt-get`):
//! a project file copied there may name another that cigen never sees.

use super::Parser;
use super::lex::Word;

impl Parser<'_> {
    /// Notes the file `word` names (`path`, when cigen can name it) if it's outside the project
    /// and not a device or one of GitHub's files.
    pub(super) fn note_outside(&mut self, word: &Word, path: Option<&str>) {
        let Some(path) = path else {
            return;
        };
        if super::written::runner_target(word)
            || super::targets::device(path)
            || !path.starts_with(['/', '~', '$'])
        {
            return;
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        if !name.is_empty() && !self.outside.iter().any(|known| known == name) {
            self.outside.push(name.to_string());
        }
    }

    /// Notes each file outside the project among a copy's or an extraction's `args`.
    pub(super) fn note_outside_args(&mut self, args: &[Word]) {
        for word in args.iter().filter(|word| !word.text.starts_with('-')) {
            let path = self.named(word, &word.text);
            self.note_outside(word, path.as_deref());
        }
    }

    /// Whether the command with `words` writes a line naming a file the step or an earlier one
    /// wrote into a file that sets later steps' environment (`echo APT_CONFIG=/tmp/x.log >>
    /// "$GITHUB_ENV"`): every later program then reads it.
    pub(super) fn exports_written(
        &self,
        words: &[Word],
        redirects: &[super::lex::Redirect],
    ) -> bool {
        redirects
            .iter()
            .any(|r| super::env_files::mentions(&r.target.text))
            && words.iter().any(|word| self.names_written(&word.text))
    }
}
