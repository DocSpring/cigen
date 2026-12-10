//! Common steps the strict reader can prove harmless, read as narrowly as they're proven (#613):
//! a checksum check fed by a pipe (`echo "<sum>  f" | sha256sum -c`), a lookup through `command`
//! (`command -v tmux`), a known place in a literal project script's arguments
//! (`tools/collect "$RUNNER_TEMP/out"`), and the working directory in a container's bind mount
//! (`docker run -v "$PWD/app:/w"`). Their risky neighbours still refuse: `sha256sum` without
//! `-c` before `sh`, `command ls`, a script named by a variable, and any other variable.

use super::Parser;
use super::lex::{Redirect, Word};

/// Programs that check checksums with `-c` or `--check`.
const CHECKSUMS: &[&str] = &[
    "sha1sum",
    "sha224sum",
    "sha256sum",
    "sha384sum",
    "sha512sum",
    "md5sum",
    "b2sum",
    "shasum",
];

/// Variables cigen knows the value of at the start of a path: the runner's temporary directory
/// and the home directory.
const KNOWN_PLACES: &[&str] = &["$RUNNER_TEMP/", "${RUNNER_TEMP}/", "$HOME/", "${HOME}/"];

/// The current directory, at the start of a bind mount's source.
const HERE: &[&str] = &["$PWD/", "${PWD}/", "$PWD:", "${PWD}:"];

/// Whether `name` with `args` checks checksums: it reads the list a pipe gives it, and the files
/// that list names, and runs none of them.
pub(super) fn checks_sums(name: &str, args: &[Word]) -> bool {
    CHECKSUMS.contains(&name)
        && args.iter().any(|word| {
            let text = word.text.as_str();
            text == "--check"
                || (text.starts_with('-') && !text.starts_with("--") && text.contains('c'))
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
    /// argument and the working directory in a container's bind mount. `prints` is a command
    /// that runs nothing, whose words open nothing.
    pub(super) fn builds_unknown_path(
        &self,
        words: &[Word],
        redirects: &[Redirect],
        prints: bool,
    ) -> bool {
        (words.iter().enumerate()).any(|(index, word)| {
            !known_place(words, index) && self.builds_a_path(word, !word.assignment && !prints)
        }) || (redirects.iter()).any(|r| self.builds_a_path(&r.target, r.reads))
    }
}

/// Whether `word` names a script in the project by a literal relative path (`tools/collect`,
/// `./scripts/x.sh`): cigen hashes it, and a known place among its arguments names no script.
fn project_script(word: &Word) -> bool {
    word.literal && word.text.contains('/') && !word.text.starts_with(['/', '~', '$', '-'])
}

/// Whether `words[index]` is a known place cigen proves harmless where it stands: an argument of a
/// literal project script that starts at `$RUNNER_TEMP` or `$HOME` (`tools/collect
/// "$RUNNER_TEMP/out"`), or a `docker run -v` source that starts at the working directory.
pub(super) fn known_place(words: &[Word], index: usize) -> bool {
    let Some(lead) = words.iter().position(|word| !word.assignment) else {
        return false;
    };
    let word = &words[index];
    let text = word.text.trim_matches(['"', '\'']);
    let only = |prefixes: &[&str], text: &str| {
        word.expansions.len() == 1 && prefixes.iter().any(|prefix| text.starts_with(prefix))
    };
    let container = matches!(words[lead].text.as_str(), "docker" | "podman");
    let mount = (index.checked_sub(1).and_then(|before| words.get(before)))
        .is_some_and(|before| matches!(before.text.as_str(), "-v" | "--volume"));
    let mount_value = ["--volume=", "-v="]
        .iter()
        .find_map(|option| text.strip_prefix(option));
    index > lead
        && ((project_script(&words[lead]) && only(KNOWN_PLACES, text))
            || (container && mount && only(HERE, text))
            || (container && mount_value.is_some_and(|value| only(HERE, value))))
}
