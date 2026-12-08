//! The file a write's target names, when cigen can name it.

use super::Parser;
use super::lex::Word;
use crate::inputs::paths::ROOT;

/// `path`'s parts, with `.` and empty ones dropped and each `..` taking the one before it;
/// None when a `..` would leave where the path starts.
fn normalised(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Whether `text` has nothing left to expand or match.
fn plain(text: &str) -> bool {
    !text.contains(['$', '`', '*', '?', '[', '{', '~', '\\'])
}

/// Whether `path` is a device a write to which leaves no file: the null device, the standard
/// streams, a descriptor or the terminal. `/dev/shm` is a directory of files.
pub(super) fn device(path: &str) -> bool {
    matches!(
        path,
        "/dev/null" | "/dev/stdout" | "/dev/stderr" | "/dev/tty"
    ) || path
        .strip_prefix("/dev/fd/")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

impl Parser<'_> {
    /// The path a write's target `text` (`word`'s, or the part of it after `of=`) names, when
    /// cigen can name it: a path in the project (from the workspace root, or relative, without
    /// leaving it), a device, a file in a temporary directory (`/tmp`, `$RUNNER_TEMP`), or one
    /// directly in the home directory that isn't a dotfile (`$HOME/out.log`). None for any other
    /// target: one cigen can't see, or an absolute or home path where a program may look for
    /// itself or its configuration (`/home/runner/.cargo/bin/rustfmt`, `~/.gitconfig`).
    pub(super) fn named(&self, word: &Word, text: &str) -> Option<String> {
        let text = text.trim_matches(['"', '\'']);
        if device(text) {
            return Some(text.to_string());
        }
        let rooted = self.rules.rooted(text);
        if let Some(rest) = rooted.strip_prefix(ROOT) {
            return plain(rest).then(|| normalised(rest)).flatten();
        }
        let home = ["~/", "$HOME/", "${HOME}/"]
            .iter()
            .find_map(|home| text.strip_prefix(home));
        if let Some(rest) = home {
            let name = normalised(rest)?;
            let in_home = !name.contains('/') && !name.starts_with('.') && !name.is_empty();
            return (plain(rest) && in_home).then(|| format!("~/{name}"));
        }
        let temporary = ["$RUNNER_TEMP/", "${RUNNER_TEMP}/", "/tmp/"]
            .iter()
            .find_map(|temp| text.strip_prefix(temp).map(|rest| (temp, rest)));
        if let Some((temp, rest)) = temporary {
            return plain(rest)
                .then(|| normalised(rest))
                .flatten()
                .map(|rest| format!("{temp}{rest}"));
        }
        if let Some(path) = super::system::listed(text).filter(|_| !word.expands && plain(text)) {
            return Some(path);
        }
        if word.expands || text.starts_with('/') || !plain(text) {
            return None;
        }
        normalised(text)
    }
}
