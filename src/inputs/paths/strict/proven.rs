//! Common steps the strict reader can prove harmless, read as narrowly as they're proven (#613):
//! a checksum check of downloaded files, fed by `echo` (`echo "<sum>  $RUNNER_TEMP/tool.tgz" |
//! sha256sum -c`), a lookup through `command` (`command -v tmux`), and a known place in a literal
//! project script's arguments (`tools/collect "$RUNNER_TEMP/out"`). Their risky neighbours still
//! refuse: a checklist from a file or naming a project file (`sha256sum -c` reads the files it
//! names, which cigen doesn't hash), `sha256sum` without `-c` before `sh`, `command ls`, a script
//! named by a variable, a glob, and any other variable.

use super::Parser;
use super::checksums::{CHECKSUMS, checks, stdin_only};
use super::lex::{Redirect, Word};

/// Variables cigen knows the value of at the start of a path outside the project: the runner's
/// temporary directory. Not `$HOME`: a GitHub-hosted runner checks the project out under it
/// (`/home/runner/work/<repo>/<repo>`).
const KNOWN_PLACES: &[&str] = &["$RUNNER_TEMP/", "${RUNNER_TEMP}/"];

/// Where a checksum checklist may name files: the runner's temporary directories, outside the
/// project, where a step downloads a tool to check. Not `$HOME`, which holds the checkout on a
/// GitHub-hosted runner.
const CHECKED_PLACES: &[&str] = &["$RUNNER_TEMP/", "${RUNNER_TEMP}/", "/tmp/"];

/// Whether `name` with `args` checks checksums: it reads the list a pipe gives it, and the files
/// that list names, and runs none of them. Only after a pipe from [`checklist`].
/// A file operand other than `-` reads a checklist from that file, not the pipe (#620), and so
/// does a redirection that reads (`-c - < vendor/SHA256SUMS`). After `--` every word but `-` is a
/// file operand.
pub(super) fn checks_sums(name: &str, args: &[Word], redirects: &[Redirect]) -> bool {
    !redirects.iter().any(|redirect| redirect.reads)
        && CHECKSUMS.contains(&name)
        && checks(args)
        && stdin_only(args)
}

/// Whether `name` with `args` is `echo` of a checksum checklist cigen sees whole, each of whose
/// files is outside the project in [`CHECKED_PLACES`] (`echo "<sum>  $RUNNER_TEMP/tool.tgz"`): a
/// file in the project isn't hashed by a check that reads it.
pub(super) fn checklist(name: &str, args: &[Word]) -> bool {
    let known = |word: &Word| {
        let text = word.text.as_str();
        let rest = CHECKED_PLACES
            .iter()
            .find_map(|place| text.split_once(place));
        !word.glob
            && !word.braced
            && (word.expansions.is_empty() || (word.expansions.len() == 1 && rest.is_some()))
    };
    if name != "echo" || args.is_empty() || !args.iter().all(known) {
        return false;
    }
    let text: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    let text = text.join(" ");
    if text.contains(['\\', '*', '?', '[', '`']) || text.split('/').any(|part| part == "..") {
        return false;
    }
    text.lines().all(|line| {
        let Some((sum, file)) = line.split_once("  ").or_else(|| line.split_once(" *")) else {
            return false;
        };
        !sum.is_empty()
            && sum.chars().all(|c| c.is_ascii_hexdigit())
            && CHECKED_PLACES.iter().any(|place| file.starts_with(place))
            && file.matches('$').count() <= 1
    })
}

/// Whether `words` (from the command word) look a program up through `command` (`command -v
/// tmux`): it prints where the program is and runs nothing.
pub(super) fn lookup(words: &[Word]) -> bool {
    words
        .first()
        .is_some_and(|word| word.literal && word.text == "command")
        && words
            .get(1)
            .is_some_and(|word| matches!(word.text.as_str(), "-v" | "-V"))
}

impl Parser<'_> {
    /// Whether the command with `words` and `redirects` reads a path built from a variable
    /// (`Parser::builds_a_path`), leaving out a known place in a literal project script's
    /// argument. `prints` is a command
    /// that runs nothing, whose words open nothing.
    pub(super) fn builds_unknown_path(
        &self,
        words: &[Word],
        redirects: &[Redirect],
        prints: bool,
    ) -> bool {
        (words.iter().enumerate()).any(|(index, word)| {
            !known_place(words, index, self.readable_logs())
                && self.builds_a_path(word, !word.assignment && !prints)
        }) || (redirects.iter()).any(|r| self.builds_a_path(&r.target, r.reads))
    }
}

/// Whether `word` names a script in the project by a literal relative path (`tools/collect`,
/// `./scripts/x.sh`): cigen hashes it, and a known place among its arguments names no script.
fn project_script(word: &Word) -> bool {
    word.literal && word.text.contains('/') && !word.text.starts_with(['/', '~', '$', '-'])
}

/// Programs that read the files they're given and run none of them, with no option that runs a
/// program (`sort --compress-program` does; `sed` and `awk` can).
pub(super) const READERS: &[&str] = &["cat", "grep", "egrep", "fgrep", "head", "tail", "wc"];

/// Whether `words[index]` is a known place cigen proves harmless where it stands: an argument of a
/// literal project script that starts at `$RUNNER_TEMP` and holds no glob (`tools/collect
/// "$RUNNER_TEMP/out"`), or one of the step's `logs` given to a program that only reads
/// ([`READERS`]: `grep -q x "$RUNNER_TEMP/up.log"`). What a reader prints is checked where it
/// goes, as any command's is.
pub(super) fn known_place(words: &[Word], index: usize, logs: &[String]) -> bool {
    let Some(lead) = words.iter().position(|word| !word.assignment) else {
        return false;
    };
    let reader = words[lead].literal && READERS.contains(&words[lead].text.as_str());
    let log = || temporary_name(&words[index]).is_some_and(|name| logs.contains(&name));
    index > lead
        && (project_script(&words[lead]) && temporary_path(&words[index]) || reader && log())
}

/// Whether `word` is a path cigen can name under the runner's temporary directory: a literal
/// path after `$RUNNER_TEMP/`, with no glob, expansion or `..` (`"$RUNNER_TEMP/up.log"`).
pub(super) fn temporary_path(word: &Word) -> bool {
    temporary_name(word).is_some()
}

/// The path under `$RUNNER_TEMP` a [`temporary_path`] names (`up.log`), with no `.` parts or
/// repeated `/`, so each spelling of one file gives one name.
pub(super) fn temporary_name(word: &Word) -> Option<String> {
    let text = word.text.trim_matches(['"', '\'']);
    let rest = KNOWN_PLACES
        .iter()
        .find_map(|place| text.strip_prefix(place))
        .filter(|rest| {
            word.expansions.len() == 1
                && !word.glob
                && !word.braced
                && !rest.contains(['*', '?', '[', '{', '$'])
                && !rest.split('/').any(|part| part == "..")
        })?;
    let parts: Vec<&str> = (rest.split('/'))
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The words of `rest`, the end of `words`, that aren't a [`known_place`].
pub(super) fn unknown(words: &[Word], rest: &[Word], logs: &[String]) -> Vec<Word> {
    let offset = words.len() - rest.len();
    (rest.iter().enumerate())
        .filter(|(index, _)| !known_place(words, offset + index, logs))
        .map(|(_, word)| word.clone())
        .collect()
}
