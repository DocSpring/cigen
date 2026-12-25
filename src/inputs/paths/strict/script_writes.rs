//! A script a step names whose writes to `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` are each
//! a line a step could write itself (#586). Each line of the script that mentions one of the
//! files is read alone with the step grammar (`env_files.rs`), so the lines that pass are the
//! ones cigen already trusts in a step's own text. Three more shapes read as those: a guard
//! (`if [ -n "${GITHUB_ENV:-}" ]; then`), a check that the variable is set
//! (`: "${GITHUB_ENV:?}"`), and a brace group of `echo` lines with one redirect
//! (`{ echo A=1; echo B=2; } >> "$GITHUB_ENV"`). Anything else that mentions a file, or a script
//! that could change what an `echo` line does, gives `false`, and the script counts as one that
//! may write anything, as before.

use super::Carried;
use super::env_files::ENV_FILES;
use crate::inputs::paths::{Move, Rules};
use regex::Regex;
use std::sync::LazyLock;

/// `if [ -n "${GITHUB_ENV:-}" ]; then` (or `test -n`, `$GITHUB_ENV`, `${GITHUB_ENV}`), with what
/// follows `then` on its line.
static GUARD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^(?:el)?if\s+(?:\[\s+-n\s+"\$\{?(?:GITHUB_ENV|GITHUB_PATH|BASH_ENV)(?::-)?\}?"\s+\]|test\s+-n\s+"\$\{?(?:GITHUB_ENV|GITHUB_PATH|BASH_ENV)(?::-)?\}?")\s*;\s*then\b\s*(.*)$"#,
    )
    .expect("a valid regex")
});

/// `: "${GITHUB_ENV:?}"` (or `${GITHUB_ENV?}`, unquoted, with a literal message after the `?`):
/// the shell stops when the variable is unset and does nothing when it's set.
static SET_CHECK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^:\s+("?)\$\{(?:GITHUB_ENV|GITHUB_PATH|BASH_ENV):?\?[^}"'`$\\]*\}("?)\s*$"#)
        .expect("a valid regex")
});

/// Whether `line` is a [`SET_CHECK`] with its quotes paired.
fn set_check(line: &str) -> bool {
    SET_CHECK
        .captures(line)
        .is_some_and(|found| found[1] == found[2])
}

/// `{ LINE; LINE; } >> "$FILE"`: the lines inside and the redirect.
static GROUP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^\{\s+(.*?);?\s*\}\s*(>>?\s*"\$\{?(?:GITHUB_ENV|GITHUB_PATH|BASH_ENV)\}?")$"#)
        .expect("a valid regex")
});

/// What could change the meaning of an `echo` line elsewhere in the script: an alias, a builtin
/// turned off, or a function named `echo`.
static REDEFINES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?m)(?:^|[\s;&|(){}])(?:alias|unalias|enable)\b|\becho\s*\(\s*\)|\bfunction\s+echo\b",
    )
    .expect("a valid regex")
});

/// `text` with each line in one of the shapes put as the grammar reads it (#586): a guard on an
/// environment file's variable as `if true; then` (on GitHub it's always set, and on CircleCI
/// reading a branch that never runs reads more, not less), a check that it's set as `true` (the
/// same: where it stops the script, the lines after it never run), and a brace group of lines
/// with one redirect as each line with that redirect, appending. Only a whole line in either
/// shape changes.
pub(in crate::inputs) fn env_file_shapes(text: &str) -> String {
    if !super::env_files::mentions(text) {
        return text.to_string();
    }
    let mut out: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let trimmed = line.trim();
        let indent = &line[..line.len() - line.trim_start().len()];
        if set_check(trimmed) {
            out.push(format!("{indent}true"));
        } else if let Some(found) = GUARD.captures(trimmed) {
            let keyword = if trimmed.starts_with("elif") {
                "elif"
            } else {
                "if"
            };
            out.push(format!("{indent}{keyword} true; then {}", &found[1]));
        } else if let Some(found) = GROUP.captures(trimmed) {
            let redirect = found[2]
                .trim_start_matches('>')
                .trim_start_matches('>')
                .trim();
            let lines: Vec<String> = (found[1].split(';'))
                .map(|inner| format!("{} >> {redirect}", inner.trim()))
                .collect();
            out.push(format!("{indent}{}", lines.join("; ")));
        } else {
            out.push(line.to_string());
        }
    }
    out.join("\n")
}

/// Whether every mention of an environment file in `text` reads as a step's own write.
pub(in crate::inputs) fn script_writes_read(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    // A workflow command, a heredoc (whose lines aren't commands), a line break cigen doesn't
    // split on, or a redefined `echo`. A write on a line that doesn't name the file: through an
    // indirect expansion (`v=GITHUB_EN; v=${v}V; echo … >> "${!v}"`), or under the directory the
    // runner keeps the files in (#586 review).
    if lower.contains("::add-path::")
        || lower.contains("::set-env ")
        || text.contains("${!")
        || text.contains("RUNNER_TEMP")
        || lower.contains("_runner_file_commands")
        || text.contains("<<")
        || text.contains('\r')
        || REDEFINES.is_match(text)
    {
        return false;
    }
    let lines: Vec<&str> = text.lines().collect();
    lines.iter().enumerate().all(|(index, line)| {
        if !super::env_files::mentions(&line.to_ascii_uppercase()) {
            return true;
        }
        // A name in another letter case (`github_path`, which Windows reads) isn't a write the
        // step grammar reads (#570).
        if !super::env_files::mentions(line) {
            return false;
        }
        // A line continued from the last, or onto the next, isn't a line alone.
        let continued = index > 0 && lines[index - 1].ends_with('\\');
        !continued && !line.ends_with('\\') && line_reads(line.trim())
    })
}

/// One line that mentions a file, read as a step's own.
fn line_reads(line: &str) -> bool {
    if line.starts_with('#') {
        return true;
    }
    if let Some(found) = GUARD.captures(line) {
        let rest = found[1].trim();
        let rest = rest.strip_suffix("fi").map_or(rest, str::trim_end);
        let rest = rest.strip_suffix(';').unwrap_or(rest).trim();
        return rest.is_empty() || line_reads(rest);
    }
    if let Some(found) = GROUP.captures(line) {
        let redirect = &found[2];
        return found[1]
            .split(';')
            .map(str::trim)
            .all(|inner| !inner.is_empty() && reads(&format!("{inner} {redirect}")));
    }
    reads(line)
}

/// Whether the step grammar reads `line` as a whole step.
fn reads(line: &str) -> bool {
    let text = crate::inputs::paths::guard::normalize(line, false);
    let moves = super::strict_moves_after(&text, false, &Rules::default(), &mut Carried::default());
    let files = ENV_FILES.iter().any(|file| line.contains(file));
    files && !moves.iter().any(|step| matches!(step, Move::Unreadable(_)))
}

#[cfg(test)]
mod tests {
    use super::script_writes_read;

    #[test]
    fn only_lines_a_step_could_write_read() {
        for text in [
            "echo A=1 >> \"$GITHUB_ENV\"\n",
            "start\n# writes to $GITHUB_ENV\necho \"A=$HOME/x\" >> \"$GITHUB_ENV\"\n",
            "if [ -n \"${GITHUB_ENV:-}\" ]; then\n  echo A=1 >> \"$GITHUB_ENV\"\nfi\n",
            "if [ -n \"$GITHUB_ENV\" ]; then echo A=1 >> \"$GITHUB_ENV\"; fi\n",
            "{ echo A=1; echo \"B=$HOME/b\"; } >> \"$GITHUB_ENV\"\n",
            "echo \"$HOME/bin\" >> \"$GITHUB_PATH\"\n",
            ": \"${GITHUB_ENV:?}\"\necho A=1 >> \"$GITHUB_ENV\"\n",
            ": ${GITHUB_PATH?}\necho \"$HOME/bin\" >> \"$GITHUB_PATH\"\n",
            ": \"${GITHUB_ENV:?run this on GitHub Actions}\"\necho A=1 >> \"$GITHUB_ENV\"\n",
        ] {
            assert!(script_writes_read(text), "{text}");
        }
        for text in [
            "echo A=$port >> \"$GITHUB_ENV\"\n",
            "cat x >> \"$GITHUB_ENV\"\n",
            "tee -a \"$GITHUB_ENV\" < x\n",
            "exec 3>>\"$GITHUB_ENV\"\n",
            "f=$GITHUB_ENV\necho A=1 >> \"$f\"\n",
            "cp x \"$GITHUB_ENV\"\n",
            "echo A=$(cat x) >> \"$GITHUB_ENV\"\n",
            "echo A=`cat x` >> \"$GITHUB_ENV\"\n",
            "eval 'echo A=1' >> \"$GITHUB_ENV\"\n",
            "cat <<EOF >> \"$GITHUB_ENV\"\nA=1\nEOF\n",
            "echo() { printf '%s\\n' \"$X\"; }\necho A=1 >> \"$GITHUB_ENV\"\n",
            "alias echo=printf\necho A=1 >> \"$GITHUB_ENV\"\n",
            "function echo { printf x; }\necho A=1 >> \"$GITHUB_ENV\"\n",
            "echo A=1 \\\n  >> \"$GITHUB_ENV\"\n",
            "echo \"::set-env name=A::1\"\n",
            "echo BASH_ENV=./x.sh >> \"$GITHUB_ENV\"\n",
            "{ echo A=1; cat x; } >> \"$GITHUB_ENV\"\n",
            "if [ -n \"${GITHUB_ENV:-}\" ]; then cat x >> \"$GITHUB_ENV\"; fi\n",
            "if [ -z \"${GITHUB_ENV:-}\" ]; then\n",
            ": \"${GITHUB_ENV:=x}\"\n",
            ": \"${GITHUB_ENV:?$(cat x)}\"\n",
            ": \"${GITHUB_ENV:?`cat x`}\"\n",
            ": \"${GITHUB_ENV:?}\" > x\n",
            ": \"${GITHUB_ENV:?}\n",
            ": \"${GITHUB_ENV:?}\"; cat x >> \"$GITHUB_ENV\"\n",
            "echo A=1 >> \"$GITHUB_ENV\"\r\n",
            "echo A=1 >> \"$GITHUB_ENV\"\nv=GITHUB_EN; v=${v}V\necho B=2 >> \"${!v}\"\n",
            "echo A=1 >> \"$GITHUB_ENV\"\necho \"B=$RUNNER_TEMP/b\" >> \"$GITHUB_ENV\"\n",
            "echo A=1 >> \"$GITHUB_ENV\"\necho B=2 >> /home/runner/work/_temp/_runner_file_commands/set_env_x\n",
            "export GITHUB_ENV=/tmp/x\necho A=1 >> \"$GITHUB_ENV\"\n",
            "GITHUB_ENV=/tmp/x\n",
            "echo \"$HOME/bin\" >> \"$github_path\"\n",
            "open(os.environ['Github_Env'], 'a').write('A=1')\n",
            "echo A=1 >> \"$GITHUB_ENV\"; echo B=2 >> \"$github_path\"\n",
        ] {
            assert!(!script_writes_read(text), "{text}");
        }
    }
}
