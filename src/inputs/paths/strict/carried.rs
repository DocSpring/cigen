//! Files a step writes outside the project, carried into the job's later steps.
//!
//! A file in or under a temporary directory (`/tmp/junit.xml`, `/tmp/artifacts/`) and a log or
//! report directly in the home directory (`~/out.txt`) are the writes outside the project a step
//! may make with content cigen didn't see (`targets::outside_write`). Nothing reads them unless
//! pointed at them, so a later step that names one, other than to read or print it, is refused as
//! one that runs a file the step wrote is (`sh /tmp/build.log`, `apt-get -c /tmp/build.log`,
//! `APT_CONFIG=/tmp/build.log apt-get`): a project file copied there may name another that cigen
//! never sees. A copy or extraction into such a directory carries every name among its arguments,
//! the directory's and the sources' (`cp tools/x.sh /tmp/` carries `tmp` and `x.sh`), since the
//! files it makes there take their names. Carried names are matched as whole path components
//! (`names_written`), so a short one (`o`) refuses only a word holding it as a component.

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
        self.carry(path);
    }

    /// Carries `path`'s last name (`/tmp/` carries `tmp`, `$RUNNER_TEMP/x.log` carries `x.log`).
    fn carry(&mut self, path: &str) {
        let name = component(path.rsplit('/').find(|part| !part.is_empty()).unwrap_or(""));
        if !name.is_empty() && !self.outside.iter().any(|known| known == name) {
            self.outside.push(name.to_string());
        }
    }

    /// Notes the files outside the project among a copy's or an extraction's `args`: when any
    /// is, every name among them, the sources' too, since the copies take their names.
    pub(super) fn note_outside_args(&mut self, args: &[Word]) {
        let words: Vec<&Word> = args
            .iter()
            .filter(|word| !word.text.starts_with('-'))
            .collect();
        let named: Vec<(&Word, Option<String>)> = words
            .iter()
            .map(|word| (*word, self.named(word, &word.text)))
            .collect();
        let outside = named.iter().any(|(word, path)| {
            !super::written::runner_target(word)
                && path
                    .as_deref()
                    .is_some_and(|path| path.starts_with(['/', '~', '$']))
        });
        if outside {
            for (word, _) in named {
                self.carry(&word.text);
            }
        }
    }

    /// Whether `part` of a word holds a carried name as one of its path components.
    pub(super) fn names_carried(&self, part: &str) -> bool {
        part.split('/')
            .map(component)
            .any(|piece| !piece.is_empty() && self.carried.iter().any(|name| name == piece))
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

/// A path component without the `$` and braces a variable is spelled with (`${RUNNER_TEMP}`).
fn component(part: &str) -> &str {
    part.trim_matches(['$', '{', '}', '"', '\''])
}
