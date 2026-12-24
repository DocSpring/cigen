//! A line that runs content the search can't see (#994): a pipe into a shell, `eval` of a string
//! that isn't fully literal, or a command substitution where a command or a script goes. What
//! runs exists only when the line runs (`sed 's,^,sh tools/,' .name | sh`,
//! `sh "$(find tools -name 'w*')"`), so the search fails closed. In a makefile, `$$(` is the
//! shell's substitution and `$(` make's own expansion, read as text. Comment lines don't count.

use super::super::own_dirs::makefile;
use regex::Regex;
use std::sync::LazyLock;

/// The shells a pipe, `xargs` or a script argument hands text to.
const SHELLS: &str = "(?:sh|bash|zsh|dash|ksh)";

/// A pipe (not `||`) into a shell, through `sudo`, `env` and the like, or into `source` or `.`
/// of `/dev/stdin`.
static PIPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        concat!(
            r"(?:^|[^|])\|&?[ \t]*",
            r"(?:(?:sudo|env|command|exec|nohup|time)[ \t]+(?:-[^ \t]+[ \t]+)*)*",
            r"(?:[A-Za-z_][A-Za-z0-9_]*=[^ \t$`'\x22()]*[ \t]+)*",
            r"(?:(?:[^ \t|;&]*/)?{shells}(?:[ \t;&|)'\x22]|$)|(?:source|\.)[ \t]+/dev/stdin)",
        ),
        shells = SHELLS
    ))
    .expect("a valid regex")
});

/// `xargs` running a shell.
static XARGS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?:^|[^A-Za-z0-9_-])xargs(?:[ \t]+[^ \t|;&]+)*?[ \t]+(?:[^ \t|;&]*/)?{SHELLS}(?:[ \t;&|)'\x22]|$)"
    ))
    .expect("a valid regex")
});

/// `eval` and its words, up to the command's end. In a makefile, make's own `$(eval` reads as
/// `@(eval` and doesn't match.
static EVAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^\(?|[;&|{ \t]|[^@]\()eval[ \t]+([^\n;&|]*)").expect("a valid regex")
});

/// A shell, `source` or `.` whose script argument holds a substitution, after its options:
/// `sh "tools/$(cat .name)"`, `bash -c "$(...)"`, `sh <(...)`.
static SCRIPT_ARG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r#"(?:^|[;&|({{ \t])(?:{SHELLS}|source|\.)[ \t]+(?:-[^ \t]*[ \t]+)*["']?[^ \t;&|]*?(?:\$\(|`|<\()"#
    ))
    .expect("a valid regex")
});

/// A command whose first word holds a substitution, after assignments that prefix it:
/// `"$(find ...)"`, `tools/$(cat .name)`, `` then `cmd` ``.
static COMMAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?:^|[;&|(!]|(?:^|[ \t;&|])\{[ \t]",
        r"|(?:^|[ \t])(?:then|do|else|if|elif|while|until|exec|time|command|sudo|nohup|xargs|env)[ \t])",
        r#"[ \t]*(?:[A-Za-z_][A-Za-z0-9_]*=[^ \t$`'"()]*[ \t]+)*"#,
        r#"["']?[^ \t;&|=()"'`\\]*(?:\$\(|`)"#,
    ))
    .expect("a valid regex")
});

/// Whether `file` holds shell: a script with a shell's extension or `#!` line, a makefile's
/// recipes, a justfile's or a `package.json`'s scripts. Other languages' text (a Rust doc
/// comment's `` `x` ``) isn't read as shell.
fn shell(file: &str, text: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    makefile(file)
        || matches!(
            name,
            "justfile" | "Justfile" | ".justfile" | "package.json" | ".envrc"
        )
        || matches!(
            extension,
            Some("sh" | "bash" | "zsh" | "ksh" | "dash" | "bats" | "just")
        )
        || (extension.is_none() && {
            let first = text.lines().next().unwrap_or_default();
            first.starts_with("#!")
                && first
                    .split(['/', ' ', '\t'])
                    .any(|word| matches!(word, "sh" | "bash" | "zsh" | "ksh" | "dash"))
        })
}

/// Whether `text`, from `file`, runs content the search can't see.
pub(super) fn runs_computed(file: &str, text: &str) -> bool {
    if !shell(file, text) {
        return false;
    }
    let shell = |c: char| matches!(c, '|' | '`') || c == '$';
    if !text.contains(shell) && !text.contains("eval") && !text.contains("<(") {
        return false;
    }
    let text = if makefile(file) {
        // make's `$(...)` and `${...}` are its own; `$$` is the shell's `$`.
        text.replace("$$", "\u{1}")
            .replace("$(", "@(")
            .replace("${", "@{")
            .replace('\u{1}', "$")
    } else {
        text.to_string()
    };
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .any(|line| {
            PIPE.is_match(line)
                || XARGS.is_match(line)
                || (EVAL.captures_iter(line)).any(|found| {
                    ["$", "`", "@(", "@{"]
                        .iter()
                        .any(|computed| found[1].contains(computed))
                })
                || SCRIPT_ARG.is_match(line)
                || COMMAND.is_match(line)
        })
}

#[cfg(test)]
mod tests {
    use super::runs_computed;

    #[test]
    fn content_run_by_a_shell_is_computed() {
        for line in [
            "cat .name | sh",
            "cat .name | bash -s",
            "cat .name |& sh",
            "cat .name | sudo -E sh",
            "cat .name | env A=1 /bin/bash",
            "cat .name | source /dev/stdin",
            "cat .name | xargs -n 1 sh",
            "echo x | sh -n",
            "eval \"$(cat .name)\"",
            "(eval $x)",
            "eval `cat .name`",
            "sh \"tools/$(cat .name)\"",
            "bash -c \"$(cat .name)\"",
            "sh <(cat .name)",
            ". tools/`cat .name`",
            "\"$(find tools -type f)\"",
            "tools/$(cat .name) --x",
            "true && $(cat .name)",
            "if `cat .name`; then :; fi",
            "CI=1 \"$(cat .name)\"",
            "x=$( $(cat .name) )",
        ] {
            assert!(runs_computed("scripts/a.sh", line), "{line}");
        }
        for line in [
            "X := $(shell cat .name | sh)",
            "\tsh \"$$(cat .name)\"",
            "\t$$(cat .name)",
            "\teval \"$$(cat .name)\"",
            "\teval $(CMD)",
        ] {
            assert!(runs_computed("Makefile", line), "{line}");
        }
    }

    #[test]
    fn only_shell_is_read_as_shell() {
        let line = "/// Holds it (`memory`): `cat x | sh`.\n";
        assert!(!runs_computed("src/main.rs", line));
        assert!(!runs_computed("README.md", line));
        assert!(runs_computed(
            "tools/run",
            "#!/usr/bin/env bash\ncat x | sh\n"
        ));
        assert!(runs_computed("tools/run", "#!/bin/sh\ncat x | sh\n"));
        assert!(!runs_computed(
            "tools/run",
            "#!/usr/bin/env python3\nx = `a` | sh\n"
        ));
        assert!(runs_computed(
            "package.json",
            "{\"scripts\":{\"a\":\"cat x | sh\"}}"
        ));
        assert!(runs_computed("justfile", "a:\n    cat x | sh\n"));
    }

    #[test]
    fn literal_runs_and_plain_substitutions_arent() {
        for line in [
            "echo \"today is $(date)\"",
            "X=$(cat .name)",
            "export Y=`cat .name`",
            "local z=$(cat .name)",
            "sh tools/plain.sh | tee log",
            "ps | grep sh",
            "true || sh tools/plain.sh",
            "cat x | shellcheck -",
            "eval \"set -e\"",
            "bash -c 'echo hi'",
            "sh tools/plain.sh \"$(date)\"",
            "if [ \"$(uname)\" = Linux ]; then echo linux; fi",
            "# eval \"$(cat .name)\" | sh",
            "label=$(basename \"$(dirname \"$x\")\")",
            "root=\"$(cd \"$(dirname \"$0\")/..\" && pwd)\"",
            "config=${HOST:-$(grep -v x .dev-host)}",
            "ssh h \"echo \\$(du -sh target)\"",
        ] {
            assert!(!runs_computed("scripts/a.sh", line), "{line}");
        }
        for line in [
            "\t$(MAKE) -C sub s",
            "\tsh $(SCRIPT)",
            "$(eval X := 1)",
            "\techo $$(date)",
            "VERSION := $(shell git describe)",
        ] {
            assert!(!runs_computed("Makefile", line), "{line}");
        }
    }
}
