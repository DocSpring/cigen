//! Programs that may run other programs named among their arguments. No list of wrappers can
//! be finished (`flock lock cp …`, `taskset -c 0 cp …`, `chrt -o 0 git …`, `script -c '…'`), so
//! the rule is turned around: a command whose program isn't known to run none of its arguments
//! counts as running each program named after it, and the write rules apply to that program
//! with the words that follow it. The text after an option such as `-c` or `--command` counts
//! as text a shell runs, read by the same grammar.
//!
//! Package managers and build tools take subcommands, packages and targets (`make install`,
//! `npm link`), read in `managers`: one is trusted only with a subcommand on its own table.

mod managers;
pub(super) mod sql;

use super::lex::Word;
use super::{Parser, Refusal, expansions, programs, unwrap};
use crate::inputs::paths::strict::why::Why;

/// Programs that run none of their arguments: they read, print, change or look up what they
/// name.
const RUN_NO_ARGUMENTS: &[&str] = &[
    "ls",
    "stat",
    "file",
    "chmod",
    "chown",
    "chgrp",
    "du",
    "df",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "diff",
    "cmp",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "sha512sum",
    "shasum",
    "date",
    "sleep",
    "uname",
    "id",
    "whoami",
    "hostname",
    "which",
    "whereis",
    "type",
    "hash",
    "unset",
    "export",
    "read",
    "wait",
    "ps",
    "nproc",
    "free",
    "pwd",
    "seq",
    "yes",
    "base64",
    "xxd",
    "od",
    "hexdump",
    "strings",
    "tree",
    "rmdir",
    "mktemp",
    "sync",
    "column",
    "fold",
    "fmt",
    "paste",
    "join",
    "comm",
    "nl",
    "rev",
    "tac",
    "expand",
    "unexpand",
    "jq",
    "yq",
    "envsubst",
    // Writers: they copy, move or extract what they name. Their options that run a program
    // (`tar --to-command`, `rsync -e`, `scp -S`) are read in `writers`.
    "cp",
    "mv",
    "ln",
    "link",
    "install",
    "rsync",
    "scp",
    "truncate",
    "patch",
    "unzip",
    "gunzip",
    "bunzip2",
    "unxz",
    "unzstd",
    "7z",
    "split",
    "cpio",
    "unrar",
    "unar",
    "tar",
    "bsdtar",
    "gtar",
    "gzip",
    "xz",
    "bzip2",
    "zstd",
    "curl",
    "wget",
    "dd",
    "shuf",
    "iconv",
    "openssl",
    // git's subcommands and their options are read in `git`.
    "git",
];

/// Programs whose `-c` (or `-e`) takes a program in their own language, or checks one.
const INTERPRETERS: &[&str] = &[
    "ruby", "perl", "node", "nodejs", "bun", "deno", "php", "sed", "gsed", "awk", "gawk", "mawk",
    "nawk",
];

/// PowerShell, whose `-c` (`-Command`, which it takes abbreviated and in any case) is
/// PowerShell, not a shell's text.
const POWERSHELL: &[&str] = &["pwsh", "powershell", "pwsh.exe", "powershell.exe"];

impl Parser<'_> {
    /// Applies the write rules to each program `program` (with `args`) may run among its
    /// arguments, and reads the text after its `-c` as a shell's.
    pub(super) fn record_wrapped(
        &mut self,
        program: &str,
        args: &[Word],
        at: usize,
    ) -> Result<(), Refusal> {
        if sql::is_client(program) {
            return sql::check(program, args, at, &self.rules.sql_env);
        }
        if POWERSHELL.contains(&program)
            && args.iter().any(|word| {
                let option = word.text.to_ascii_lowercase();
                let option = option.trim_start_matches(['-', '/']);
                word.text.starts_with(['-', '/'])
                    && !option.is_empty()
                    && ["command", "encodedcommand", "ec", "commandwithargs", "cwa"]
                        .iter()
                        .any(|full| full.starts_with(option))
            })
        {
            return Err((Why::PowerShellCommand, at));
        }
        let manager = managers::read(program, args, at)?;
        if let managers::Read::Text(script) = manager {
            return self.record_text(script, at);
        }
        if expansions::reads_without_running(program)
            || RUN_NO_ARGUMENTS.contains(&program)
            // A cloud copy runs none of its words (`az storage blob download -c container`);
            // rclone's `--password-command` runs one. An upload finds no destination, but the
            // scan would read its `cp` as a copy into the project; a copy with no remote cigen
            // reads counts every operand as one instead (#667).
            || (program != "rclone" && super::writers::buckets::destinations(program, args).is_some())
            || programs::is_shell(program)
            || matches!(manager, managers::Read::Trusted)
        {
            return Ok(());
        }
        // An interpreter's `-c` takes its own language (`inline`).
        let interpreter = INTERPRETERS.contains(&program) || program.starts_with("python");
        let mut index = 0;
        while let Some(word) = args.get(index) {
            index += 1;
            let text = word.text.as_str();
            if let Some(script) = shell_option(text, args.get(index)).filter(|_| !interpreter) {
                self.record_text(script, at)?;
                continue;
            }
            // A quoted name is the program it names (`"cp"`, `c'p'`); one that expands is a
            // value cigen can't see, refused on its own (`expansions`).
            if text.starts_with('-') || word.expands {
                continue;
            }
            let name = unwrap::base(text);
            // A package manager it runs reads its own options (`pnpm dlx npm@10 --userconfig x`,
            // `pnpm exec env npm …`), at any version.
            let manager = name
                .rfind('@')
                .filter(|at| *at > 0)
                .map_or(name, |at| &name[..at]);
            managers::read(manager, &args[index..], at)?;
            if self.calls_after_write(name) {
                return Err((Why::FunctionAfterWrite, at));
            }
            if let Some(why) = self.build_after_write(name) {
                return Err((why, at));
            }
            self.record_writer(name, &args[index..], at, false)?;
            self.check_hooks(name, &args[index..], at)?;
        }
        Ok(())
    }
}

/// The text a shell runs that the option `text` takes: the next word after `-c`, `--command` or
/// a cluster ending in `c` (`-qec`), or the value of `--command=`.
fn shell_option<'a>(text: &'a str, next: Option<&'a Word>) -> Option<&'a str> {
    if let Some(script) = text.strip_prefix("--command=") {
        return Some(script);
    }
    let takes = text == "--command"
        || text
            .strip_prefix('-')
            .is_some_and(|letters| !letters.starts_with('-') && letters.ends_with('c'));
    takes.then(|| next.map(|word| word.text.as_str())).flatten()
}
