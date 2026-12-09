//! What the strict grammar refuses in a simple command's words, wherever the command is: a
//! command that changes how later commands run (aliases, traps, shell options, startup files),
//! a variable `cd` reads, and a write to `$GITHUB_ENV` or `$BASH_ENV` cigen can't read.

use super::Refusal;
use super::env_files;
use super::lex::Word;
use super::path_var;
use super::wrappers;
use crate::inputs::paths::strict::why::Why;

/// Command words that start a construct the grammar doesn't read, or change how later commands
/// run (an alias or trap can hold a move; `shopt` and `set -o` change what a pipe or a word
/// does; `mapfile -C` runs a callback; `kill` can run a trap).
pub(super) const REFUSED: &[(&str, Why)] = &[
    ("select", Why::Select),
    ("function", Why::FunctionKeyword),
    ("coproc", Why::Coprocess),
    ("eval", Why::Eval),
    ("source", Why::Source),
    (".", Why::Source),
    ("trap", Why::Trap),
    ("alias", Why::Alias),
    ("shopt", Why::Shopt),
    ("mapfile", Why::Mapfile),
    ("readarray", Why::Readarray),
    ("fc", Why::Fc),
    ("history", Why::History),
    ("enable", Why::Enable),
    ("kill", Why::Kill),
    ("let", Why::Let),
    ("iex", Why::InvokeExpression),
    ("invoke-expression", Why::InvokeExpression),
    ("call", Why::Call),
    ("command", Why::CommandBuiltin),
    ("builtin", Why::Builtin),
    ("exec", Why::Exec),
];

/// Variables that decide where a `cd`, `cd -`, `popd` or `~` goes: a word that sets or names
/// one (`CDPATH=…`, `export HOME`, `read CDPATH`, `declare -n ref=CDPATH`) is refused.
pub(super) const DIRECTORY_VARIABLES: &[&str] = &["CDPATH", "OLDPWD", "DIRSTACK", "HOME", "PWD"];

/// Variables the runner sets that the grammar reads as fixed: where the workspace and the
/// temporary directory are, and GitHub's files for outputs and the summary. A step that sets one
/// (`GITHUB_OUTPUT=Makefile`) would turn a write cigen takes for harmless into any other.
pub(super) const RUNNER_VARIABLES: &[&str] = &[
    "GITHUB_WORKSPACE",
    "RUNNER_TEMP",
    "RUNNER_TOOL_CACHE",
    "GITHUB_OUTPUT",
    "GITHUB_STEP_SUMMARY",
    "GITHUB_STATE",
];

/// Variables that change how a later script starts or runs: the files bash or sh runs before
/// it (`BASH_ENV`, `ENV`), a command run before each prompt, and shell options and parsing.
/// One set for a later step, through `$GITHUB_ENV` or `$BASH_ENV`, acts there.
pub(super) const STARTUP_VARIABLES: &[&str] = &[
    "BASH_ENV",
    "ENV",
    "PROMPT_COMMAND",
    "SHELLOPTS",
    "BASHOPTS",
    "PS4",
    "IFS",
    "GLOBIGNORE",
    "BASH_XTRACEFD",
    "BASH_COMPAT",
    "BASH_LOADABLES_PATH",
    "POSIXLY_CORRECT",
];

/// `set` options the grammar knows don't change how commands run: errexit and its kin.
const SET_OPTIONS: &[&str] = &["errexit", "nounset", "xtrace", "pipefail", "verbose"];

/// Refuses a simple command whose `words` (redirection targets included in `targets`) set or
/// name a variable that decides where `cd` goes or what runs at startup, change `PATH` other
/// than with directories outside the project (`path_var`), or mention `$GITHUB_ENV`,
/// `$GITHUB_PATH` or `$BASH_ENV` other than in a write the grammar reads (`env_files`).
pub(super) fn check_words(
    words: &[Word],
    targets: &[String],
    at: usize,
    rooted: &dyn Fn(&str) -> String,
) -> Result<(), Refusal> {
    let texts = words
        .iter()
        .map(|word| word.text.as_str())
        .chain(targets.iter().map(String::as_str));
    for text in texts.clone() {
        let (name, value) = text.split_once('=').unwrap_or((text, ""));
        let sets_directory_variable = DIRECTORY_VARIABLES.contains(&name)
            || DIRECTORY_VARIABLES.contains(&value)
            || ["CDPATH", "OLDPWD", "DIRSTACK"]
                .iter()
                .any(|variable| text.contains(variable));
        if sets_directory_variable {
            return Err((Why::CdVariable, at));
        }
        // `PATH` itself (`printf -v PATH`, `read PATH`, `export PATH`), or set to anything but
        // directories outside the project.
        let changes_path = (name == "PATH"
            && !(text.contains('=') && path_var::safe(value, false, rooted)))
            || value == "PATH";
        if changes_path {
            return Err((Why::PathChange, at));
        }
        // A program another program runs (`RUSTC_WRAPPER`, `GOFLAGS=-toolexec=…`), named or
        // set to anything but programs outside the project.
        let changes_program = (wrappers::names_a_program(name)
            && !(text.contains('=') && wrappers::safe(name, value, rooted)))
            || wrappers::names_a_program(value);
        if changes_program {
            return Err((Why::ProgramVariable, at));
        }
        if RUNNER_VARIABLES.contains(&name) || RUNNER_VARIABLES.contains(&value) {
            return Err((Why::RunnerVariable, at));
        }
        // GitHub's old workflow commands (`::add-path::`, `::set-env name=X::`) change later
        // steps the way `$GITHUB_PATH` and `$GITHUB_ENV` do, where a runner still allows them;
        // the runner reads their names in any letter case (#532).
        let lower = text.to_ascii_lowercase();
        if lower.contains("::add-path") || lower.contains("::set-env") {
            return Err((Why::WorkflowCommand, at));
        }
        if STARTUP_VARIABLES.contains(&name) || STARTUP_VARIABLES.contains(&value) {
            return Err((Why::StartupVariable, at));
        }
    }
    if texts.clone().any(env_files::mentions) {
        return env_files::check(words, targets, at, rooted);
    }
    Ok(())
}

/// Refuses `set` with an option beyond errexit and its kin (`-T`, `-o functrace`, `-k`):
/// those change how later commands run. The words after `--` set the positional parameters
/// (`set -- tests/*.rs`, #553), which are data, as an assignment's value is: `$1` and `$@` are
/// values cigen doesn't see wherever they stand later. Only one that expands is refused.
pub(super) fn check_set(args: &[Word], at: usize) -> Result<(), Refusal> {
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word.expands {
            return Err((Why::SetExpansion, at));
        }
        let text = word.text.as_str();
        if text == "--" && word.literal {
            if words.any(|word| word.expands) {
                return Err((Why::SetExpansion, at));
            }
            return Ok(());
        }
        if text == "-o" || text == "+o" {
            match words.next() {
                Some(option) if SET_OPTIONS.contains(&option.text.as_str()) => continue,
                _ => return Err((Why::SetLongOption, at)),
            }
        }
        let flags = text.strip_prefix(['-', '+']).unwrap_or("");
        let known = !flags.is_empty() && flags.chars().all(|flag| "euxv".contains(flag));
        let option_then_name = flags.ends_with('o')
            && flags[..flags.len() - 1]
                .chars()
                .all(|flag| "euxv".contains(flag));
        if option_then_name {
            match words.next() {
                Some(option) if SET_OPTIONS.contains(&option.text.as_str()) => continue,
                _ => return Err((Why::SetLongOption, at)),
            }
        }
        if !known {
            return Err((Why::SetOption, at));
        }
    }
    Ok(())
}
