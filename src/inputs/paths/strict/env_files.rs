//! Writes to the files that change later steps: `$GITHUB_ENV` sets their environment, and
//! `$BASH_ENV` holds a script bash sources before each of them (on CircleCI, before each step).
//! The grammar accepts one shape only: `echo LINE >> "$GITHUB_ENV"` (or `$BASH_ENV`), where
//! LINE sets a variable that can't change how a later script runs or where it goes, to a value
//! whose only expansions are directories the runner sets. In `$BASH_ENV`, LINE may also be a
//! fixed `unset NAME...` (or `unset -v NAME...`) of plain names none of those checks guard
//! (#801): it runs nothing and names no file. Any other mention of either file is refused, so
//! a write cigen can't read never leaves a later step's moves unseen.

use super::Refusal;
use super::checks::{DIRECTORY_VARIABLES, STARTUP_VARIABLES};
use super::lex::Word;
use super::path_var;
use super::wrappers;
use crate::inputs::paths::strict::why::Why;

/// The files, by the variable that names them.
pub(super) const ENV_FILES: &[&str] = &["GITHUB_ENV", "GITHUB_PATH", "BASH_ENV"];

/// Variables a value may expand: directories the runner sets before the step starts.
const RUNNER_DIRECTORIES: &[&str] = &["PWD", "GITHUB_WORKSPACE", "HOME", "RUNNER_TEMP"];

const REFUSED: Why = Why::EnvFile;

/// Whether `text` names one of the files.
pub(in crate::inputs) fn mentions(text: &str) -> bool {
    ENV_FILES.iter().any(|file| text.contains(file))
}

/// Checks a simple command (`words`, redirection `targets`) that mentions one of the files.
pub(super) fn check(
    words: &[Word],
    targets: &[String],
    at: usize,
    rooted: &dyn Fn(&str) -> String,
) -> Result<(), Refusal> {
    let file = targets.iter().find_map(|target| {
        ENV_FILES
            .iter()
            .find(|file| [format!("${file}"), format!("${{{file}}}")].contains(target))
    });
    let others_mention = targets.iter().filter(|target| mentions(target)).count() > 1
        || words.iter().any(|word| mentions(&word.text));
    let (Some(file), false) = (file, others_mention) else {
        return Err((REFUSED, at));
    };
    let [echo, args @ ..] = words else {
        return Err((REFUSED, at));
    };
    let options = args.iter().any(|word| word.text.starts_with('-'));
    if echo.text != "echo" || !echo.literal || args.is_empty() || options {
        return Err((REFUSED, at));
    }
    let line = args
        .iter()
        .map(|word| word.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    // A line of `$GITHUB_PATH` is a directory put in front of later steps' `PATH`.
    if *file == "GITHUB_PATH" {
        return match path_var::safe(&line, true, rooted) {
            true => Ok(()),
            false => Err((REFUSED, at)),
        };
    }
    // Only a script bash sources needs `export`, and reads quotes.
    let sourced = *file == "BASH_ENV";
    if let Some(names) = line.strip_prefix("unset ").filter(|_| sourced) {
        return match unset_safe(names) {
            true => Ok(()),
            false => Err((REFUSED, at)),
        };
    }
    let assignment = match line.strip_prefix("export ") {
        Some(rest) if sourced => rest,
        _ => line.as_str(),
    };
    // `export PATH=…` in the sourced script reads like a `PATH` change in the step.
    let path = match assignment.split_once('=') {
        Some(("PATH", value)) => path_var::safe(value, false, rooted),
        // A program another one runs must be outside the project too.
        Some((name, value)) => {
            wrappers::exported_safe(name, value, rooted)
                && (safe_assignment(assignment, sourced)
                    || (!sourced && url_assignment(assignment)))
        }
        None => false,
    };
    if path { Ok(()) } else { Err((REFUSED, at)) }
}

/// The words after `unset` in a sourced line: `-v` at most, then plain names, each one no check
/// guards. Unsetting `PATH`, a startup or directory variable, a runner's file or directory, a
/// program another runs (`RUSTC_WRAPPER`) or the loader's (`LD_*`) changes what later steps run
/// or where they look, so it's refused (fails closed).
fn unset_safe(names: &str) -> bool {
    let names = names.strip_prefix("-v ").unwrap_or(names);
    let names: Vec<&str> = names.split(' ').filter(|name| !name.is_empty()).collect();
    !names.is_empty()
        && names.iter().all(|name| {
            plain_name(name)
                && !name.starts_with("LD_")
                && *name != super::UNSECURE_COMMANDS
                && !super::variable_changes_commands(name)
        })
}

/// A shell variable's name: letters, digits and `_`, not starting with a digit.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `NAME=VALUE`, where NAME is neither a startup nor a directory variable and VALUE is plain
/// text and runner directories (in double quotes, when `quotes`).
fn safe_assignment(text: &str, quotes: bool) -> bool {
    let Some((name, value)) = text.split_once('=') else {
        return false;
    };
    if !plain_name(name)
        || STARTUP_VARIABLES.contains(&name)
        || DIRECTORY_VARIABLES.contains(&name)
        || name == super::UNSECURE_COMMANDS
    {
        return false;
    }
    let value = match value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        Some(inner) if quotes => inner,
        _ => value,
    };
    plain_value(value)
}

/// `NAME=VALUE` in a `$GITHUB_ENV` line, where VALUE starts with a literal `http://` or
/// `https://` and each expansion in it is a runner directory or a trim to a safe set of
/// characters (`${port%%[!0-9]*}`, `lex::trimmed_class`, #586). GitHub reads the file line by
/// line, so a plain `$port` could hold a line break and set any variable; the trim can't. A URL
/// names no file in the checkout.
fn url_assignment(text: &str) -> bool {
    let Some((name, value)) = text.split_once('=') else {
        return false;
    };
    if !plain_name(name)
        || STARTUP_VARIABLES.contains(&name)
        || DIRECTORY_VARIABLES.contains(&name)
        || name == super::UNSECURE_COMMANDS
    {
        return false;
    }
    let Some(rest) = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
    else {
        return false;
    };
    // Each trim stands in for plain text, and the rest must be a plain value.
    let mut plain = String::new();
    let mut rest = rest;
    while let Some(at) = rest.find("${") {
        plain.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        let length = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let Some(class) = super::lex::trimmed_class(&after[length..]) else {
            // A runner directory (`${HOME}`) is checked by `plain_value` as written.
            plain.push_str("${");
            rest = after;
            continue;
        };
        if !plain_name(&after[..length]) {
            return false;
        }
        plain.push_str("trimmed");
        rest = &after[length + "%%[!".len() + class.len() + "]*}".len()..];
    }
    plain.push_str(rest);
    plain_value(&plain)
}

/// Letters, digits, `_-./:@+,%`, a number (`$#`), and `$NAME` or `${NAME}` for a runner
/// directory.
fn plain_value(value: &str) -> bool {
    let mut rest = value;
    while let Some(c) = rest.chars().next() {
        if c == '$' {
            let after = &rest[1..];
            // A number (`lex/number.rs`), or a typed `$#` or `$?`: a line of `$GITHUB_ENV`
            // only sets a variable to it.
            if let Some(after) = after.strip_prefix("{#}") {
                rest = after;
                continue;
            }
            if after.starts_with(['#', '?']) {
                rest = &after[1..];
                continue;
            }
            let (name, length) = match after.strip_prefix('{') {
                Some(inner) => match inner.find('}') {
                    Some(close) => (&inner[..close], close + 2),
                    None => return false,
                },
                None => {
                    let length = after
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .unwrap_or(after.len());
                    (&after[..length], length)
                }
            };
            if !RUNNER_DIRECTORIES.contains(&name) {
                return false;
            }
            rest = &after[length..];
        } else if c.is_ascii_alphanumeric() || "_-./:@+,%".contains(c) {
            rest = &rest[1..];
        } else {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{safe_assignment, unset_safe};

    #[test]
    fn only_plain_unguarded_names_are_unset() {
        for safe in ["NODE_ENV APP_ENV DATABASE_URL", "-v NODE_ENV", "X", "A  B"] {
            assert!(unset_safe(safe), "{safe}");
        }
        for refused in [
            "",
            "-v",
            "-f deploy",
            "-fv X",
            "-n X",
            "X PATH",
            "BASH_ENV",
            "ENV",
            "CDPATH",
            "IFS",
            "GLOBIGNORE",
            "SHELLOPTS",
            "BASHOPTS",
            "PS4",
            "HOME",
            "LD_PRELOAD",
            "LD_LIBRARY_PATH",
            "RUNNER_TEMP",
            "GITHUB_ENV",
            "ACTIONS_ALLOW_UNSECURE_COMMANDS",
            "RUSTC_WRAPPER",
            "$X",
            "${X}",
            "X$(id)",
            "X;cd",
            "1X",
            "X=1",
        ] {
            assert!(!unset_safe(refused), "{refused}");
        }
    }

    #[test]
    fn only_plain_values_of_harmless_variables_are_safe() {
        for safe in [
            "BUNDLE_PATH=$PWD/vendor/bundle",
            "CACHE=${HOME}/.cache/x",
            "TOOL=$RUNNER_TEMP/tool",
            "X=1.2.3",
        ] {
            assert!(safe_assignment(safe, false), "{safe}");
        }
        assert!(safe_assignment("KACHE_DIR=\"$HOME/.cache/kache\"", true));
        for unsafe_ in [
            "BASH_ENV=tools/env.sh",
            "ENV=x",
            "PROMPT_COMMAND=cd",
            "SHELLOPTS=x",
            "CDPATH=tools",
            "HOME=tools",
            "PATH=$HOME/bin:$PATH",
            "X=$OTHER",
            "X=$(cd ..)",
            "X=`pwd`",
            "X=a b",
            "X=a;cd ..",
            "X=a\\nENV=b",
            "X=${HOME:-x}",
            "=x",
            "1X=x",
            "X",
        ] {
            assert!(!safe_assignment(unsafe_, true), "{unsafe_}");
        }
        assert!(
            !safe_assignment("X=\"$HOME\"", false),
            "quotes only where sourced"
        );
    }
}
