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

pub(super) mod across;
pub(super) mod targets;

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

    /// Notes the files outside the project among the `args` of a copy or an extraction by
    /// `program`: when any is, every name among them, the sources' too, since the copies take
    /// their names.
    pub(super) fn note_outside_args(&mut self, program: &str, args: &[Word]) {
        let named: Vec<(&Word, &str, Option<String>)> = targets::paths(program, args)
            .into_iter()
            .map(|(word, text)| (word, text, self.named(word, text)))
            .collect();
        let outside = named.iter().any(|(word, _, path)| {
            !super::written::runner_target(word)
                && path
                    .as_deref()
                    .is_some_and(|path| path.starts_with(['/', '~', '$']))
        });
        if outside {
            for (_, text, _) in named {
                self.carry(text);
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

/// The path an argument may name, read widely: the word itself, a long option's value
/// (`--target-directory=/tmp/d`) or a short cluster's from its first `/`, `~` or `$`
/// (`-rt/tmp/d`, `-C$RUNNER_TEMP/u`). `None` for an option with no path in it. Programs
/// [`targets`] knows read their options exactly instead.
pub(super) fn path_text(text: &str) -> Option<&str> {
    if text.starts_with("--") {
        // A directory option's value, any other's only when it's a path outside the project
        // (`--exclude=*.tmp` names no file).
        let (name, value) = text.split_once('=')?;
        let directory = name.len() > 4
            && ["--target-directory", "--directory"]
                .iter()
                .any(|option| option.starts_with(name));
        return (directory
            || value
                .trim_start_matches(['"', '\''])
                .starts_with(['/', '~', '$']))
        .then_some(value);
    }
    if text.starts_with('-') {
        return text.find(['/', '~', '$']).map(|at| &text[at..]);
    }
    Some(text)
}

/// Where a temporary directory starts, in the spellings a step may use for it.
const TEMPORARY: &[&str] = &[
    "/tmp/",
    "/var/tmp/",
    "/private/tmp/",
    "/dev/shm/",
    "/__w/_temp/",
    "$RUNNER_TEMP",
    "${RUNNER_TEMP}",
    "$TMPDIR",
    "${TMPDIR}",
];

/// Programs whose first argument that isn't an option is a script they run.
const RUN_SCRIPTS: &[&str] = &[
    ".", "source", "exec", "python", "python3", "node", "ruby", "perl", "php", "Rscript", "lua",
];

/// Whether the command `name` with `args` runs a script from a temporary directory: the command
/// itself, or the script a shell or interpreter runs (`sh /tmp/d/x`, `bash --rcfile=/tmp/r`,
/// `sudo python3 $RUNNER_TEMP/x.py`). An earlier step, an `actions/cache` or a downloaded
/// artifact may have filled it from project files cigen can't name, so their edits must move
/// the hash, and can't.
pub(super) fn runs_temporary(name: &str, args: &[Word]) -> bool {
    let temporary = |text: &str| {
        let text = text.trim_matches(['"', '\'']);
        text == "/tmp" || TEMPORARY.iter().any(|temp| text.starts_with(temp))
    };
    if temporary(name) {
        return true;
    }
    let words: Vec<&str> = std::iter::once(name)
        .chain(args.iter().map(|word| word.text.as_str()))
        .collect();
    let Some(runner) = words.iter().position(|word| {
        !word.contains('/') && (super::programs::is_shell(word) || RUN_SCRIPTS.contains(word))
    }) else {
        return false;
    };
    for word in &words[runner + 1..] {
        if !word.starts_with('-') {
            return temporary(word);
        }
        if path_text(word).is_some_and(temporary) {
            return true;
        }
    }
    false
}

/// A path component without the `$` and braces a variable is spelled with (`${RUNNER_TEMP}`).
fn component(part: &str) -> &str {
    part.trim_matches(['$', '{', '}', '"', '\''])
}
