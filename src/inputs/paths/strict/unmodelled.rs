//! Writes by programs cigen doesn't model (#564). `mkdir`, `touch`, `chmod`, `rm`, `chown`,
//! `setfacl`, `mkfifo` and any other program may change the files it names, and no list of them
//! can be finished, so the rule is turned around: every program but one that only reads,
//! prints, tests or moves ([`READS_ONLY`]) counts as writing each path it names. A relative path
//! that climbs out of the project from where the command runs (`cd a/b && mkdir ../../../y`)
//! goes to the step walk, as a copy's does (`Carried::climbs`), and an absolute or home path is
//! held to the rules for a write outside the project (`outside_write`): `/tmp`, `$RUNNER_TEMP`,
//! a device and a log or report pass, and `chmod +x ~/.local/bin/x` doesn't. A path cigen can't
//! name (`"$OUT"`) isn't refused here: it's a value, and the rules for values apply.
//!
//! The programs `writers` and `written` model (copies, links, moves, archives, compressors,
//! downloads, `tee`, `dd`, `sed`) are left to them: they read which of their words are targets
//! (`ln -s ../.. up` writes `up`, not `../..`) and what's written (`tee /etc/apt/…`).

use super::lex::Word;
use super::{Parser, Refusal};
use crate::inputs::paths::strict::why::Why;

/// Programs that only read, print or test what they name, move the shell, or run it (a script
/// run is read by the rules for scripts, not as a write).
const READS_ONLY: &[&str] = &[
    "echo",
    "printf",
    "cat",
    "ls",
    "stat",
    "file",
    "head",
    "tail",
    "less",
    "more",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "wc",
    "diff",
    "cmp",
    "md5sum",
    "sha1sum",
    "sha224sum",
    "sha256sum",
    "sha384sum",
    "sha512sum",
    "shasum",
    "b2sum",
    "cksum",
    "du",
    "df",
    "test",
    "[",
    "[[",
    "readlink",
    "realpath",
    "basename",
    "dirname",
    "which",
    "whereis",
    "type",
    "command",
    "hash",
    "cd",
    "pushd",
    "popd",
    "source",
    ".",
    "export",
    "unset",
    "read",
    "true",
    "false",
    ":",
    "exit",
    "return",
    "set",
    "shift",
    "local",
    "declare",
    "typeset",
    "readonly",
    "strings",
    "od",
    "xxd",
    "hexdump",
    "tree",
    "nproc",
    "uname",
    "id",
    "whoami",
    "date",
    "sleep",
    "wait",
    "sh",
    "bash",
    "dash",
    "zsh",
    "ksh",
];

impl Parser<'_> {
    /// Refuses the command `program` with `args` when it may write outside the project by a path
    /// it names, or hands a path that climbs out to the step walk.
    pub(super) fn record_unmodelled(
        &self,
        program: &str,
        args: &[Word],
        modelled: bool,
        at: usize,
    ) -> Result<(), Refusal> {
        if modelled || READS_ONLY.contains(&program) || empty_folder(program, args) {
            return Ok(());
        }
        for word in args {
            let text = word.text.trim_matches(['"', '\'']);
            // An option's value written with `=` (`--prefix=/usr/local`, `DESTDIR=/opt/x`).
            let value = match text.split_once('=') {
                Some((key, value)) if key.trim_start_matches('-').chars().all(name_char) => value,
                Some(_) => continue,
                None if text.starts_with('-') => continue,
                None => text,
            };
            if value.is_empty() || value.contains([':', ' ', '\t', '\n']) {
                continue;
            }
            if self.writes_outside(word, value) {
                return Err((Why::SystemSettings, at));
            }
        }
        Ok(())
    }

    /// Whether a write to `text` (`word`'s) leaves the project where a program may find it. A
    /// relative path that climbs out is noted for the step walk instead.
    fn writes_outside(&self, word: &Word, text: &str) -> bool {
        // A device is read or written, never made (`/dev/zero`); `/dev/shm` is a folder.
        let device = ["/dev/", "/proc/", "/sys/"]
            .iter()
            .any(|dir| text.starts_with(dir));
        if device && !text.starts_with("/dev/shm/") {
            return false;
        }
        if let Some(path) = self.named(word, text) {
            return self.outside_write(word, Some(&path), None);
        }
        let home = ["~/", "$HOME/", "${HOME}/"]
            .iter()
            .any(|home| text.starts_with(home));
        let plain =
            !text.contains(['`', '*', '?', '[', '{', '\\']) && (home || !text.contains('$'));
        (text.starts_with('/') || home) && plain && self.outside_write(word, Some(text), None)
    }
}

/// Whether `program` with `args` only makes empty folders: `mkdir` with no option but `-p` and
/// `-v` (`mkdir -p ~/.ssh`). An empty folder carries no content, and a file written into it
/// later is a write of its own. `-m` and `--mode` change what may run there, so they count.
fn empty_folder(program: &str, args: &[Word]) -> bool {
    program == "mkdir"
        && args.iter().all(|word| {
            let text = word.text.as_str();
            match text.strip_prefix("--") {
                Some(long) => matches!(long, "" | "parents" | "verbose"),
                None => text.strip_prefix('-').is_none_or(|letters| {
                    !letters.is_empty() && letters.chars().all(|c| matches!(c, 'p' | 'v'))
                }),
            }
        })
}

/// Whether `c` may stand in an option's or a variable's name.
fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-')
}
