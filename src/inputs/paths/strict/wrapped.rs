//! Programs that may run other programs named among their arguments. No list of wrappers can
//! be finished (`flock lock cp …`, `taskset -c 0 cp …`, `chrt -o 0 git …`, `script -c '…'`), so
//! the rule is turned around: a command whose program isn't known to run none of its arguments
//! counts as running each program named after it, and the write rules apply to that program
//! with the words that follow it. The text after an option such as `-c` or `--command` counts
//! as text a shell runs, read by the same grammar.
//!
//! Package managers and build tools take subcommands, packages and targets (`make install`,
//! `npm link`), so they are known, but their `exec` and `run` subcommands are wrappers
//! (`bundle exec cp …`).

use super::lex::Word;
use super::{Parser, Refusal, expansions, programs, unwrap};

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
    // Writers: they copy, move or extract what they name, and run none of it.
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
    // git reads its own options (`git.rs`).
    "git",
];

/// Package managers, version managers and build tools: their words are subcommands, packages
/// and targets.
const SUBCOMMANDS: &[&str] = &[
    "make",
    "gmake",
    "cmake",
    "ninja",
    "just",
    "task",
    "rake",
    "npm",
    "pnpm",
    "yarn",
    "bun",
    "corepack",
    "volta",
    "pip",
    "pip3",
    "pipx",
    "uv",
    "poetry",
    "pdm",
    "hatch",
    "rye",
    "conda",
    "mamba",
    "micromamba",
    "bundle",
    "bundler",
    "gem",
    "cargo",
    "rustup",
    "go",
    "apt-get",
    "apt",
    "aptitude",
    "dnf",
    "yum",
    "apk",
    "zypper",
    "pacman",
    "brew",
    "port",
    "choco",
    "scoop",
    "winget",
    "snap",
    "asdf",
    "mise",
    "rtx",
    "rbenv",
    "pyenv",
    "nodenv",
    "goenv",
    "tfenv",
    "sdk",
    "opam",
    "stack",
    "cabal",
    "luarocks",
    "gradle",
    "gradlew",
    "mvn",
    "mvnw",
    "dotnet",
    "nuget",
    "composer",
    "mix",
    "rebar3",
    "helm",
    "kubectl",
    "gh",
    "swift",
    "pod",
    "flutter",
    "dart",
    "bazel",
    "bazelisk",
    "tlmgr",
];

/// Programs whose `-c` (or `-e`) takes a program in their own language, or checks one.
const INTERPRETERS: &[&str] = &[
    "ruby", "perl", "node", "nodejs", "bun", "deno", "php", "sed", "gsed", "awk", "gawk", "mawk",
    "nawk",
];

/// Database clients, whose `-c` and `-e` take SQL, not shell text.
const SQL_CLIENTS: &[&str] = &["psql", "mysql", "mariadb", "sqlite3"];

/// Refuses a database client's arguments that may run a program: psql's and mysql's `\!`
/// and other backslash commands, mysql's `system`, sqlite's `.shell` and `.system`, and
/// PostgreSQL's `COPY … PROGRAM`. Any other SQL runs nothing on the runner.
fn sql(args: &[Word], at: usize) -> Result<(), Refusal> {
    let runs = args.iter().any(|word| {
        let text = word.text.to_ascii_lowercase();
        text.contains('\\')
            || ["program", "system", ".shell"]
                .iter()
                .any(|w| text.contains(w))
    });
    if runs {
        return Err((
            "a database client's command that may run a program (`\\!`, `system`, `PROGRAM`)",
            at,
        ));
    }
    Ok(())
}

/// Their subcommands that run a program named after them.
const RUNNING_SUBCOMMANDS: &[&str] = &["exec", "run", "x", "dlx"];

impl Parser<'_> {
    /// Applies the write rules to each program `program` (with `args`) may run among its
    /// arguments, and reads the text after its `-c` as a shell's.
    pub(super) fn record_wrapped(
        &mut self,
        program: &str,
        args: &[Word],
        at: usize,
    ) -> Result<(), Refusal> {
        if SQL_CLIENTS.contains(&program) {
            return sql(args, at);
        }
        let subcommand = args.first().map(|word| word.text.as_str());
        if expansions::reads_without_running(program)
            || RUN_NO_ARGUMENTS.contains(&program)
            || programs::is_shell(program)
            || (SUBCOMMANDS.contains(&program)
                && !subcommand.is_some_and(|sub| RUNNING_SUBCOMMANDS.contains(&sub)))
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
            if text.starts_with('-') || !word.literal {
                continue;
            }
            let name = unwrap::base(text);
            if self.calls_after_write(name) {
                return Err(("a function called after a write it may run", at));
            }
            if self.builds_after_write(name) {
                return Err((
                    "a build tool after a write: a committed build file may include what the step wrote",
                    at,
                ));
            }
            self.record_writer(name, &args[index..], at)?;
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
