//! Every step's script is placed only if this small grammar reads all of it. It reads plain
//! commands and words, simple quotes, `;`, `&`, `&&`, `||`, newlines, comments, pipes of
//! commands that don't move, `if … fi`, subshells, redirections, `set -e` and `exit`, and `cd`,
//! `pushd` and `popd` with literal arguments; and loops, `case`, `{ }` groups and functions that
//! don't move (see `compound`). Anything else is an error, so whatever the grammar can't read
//! costs a run, never a skip.

mod background;
mod built;
mod carried;
pub(in crate::inputs) use carried::folders;
mod checks;
mod checksums;
mod complete;
pub(in crate::inputs) use complete::complete;
mod compound;
mod counters;
mod env_files;
mod expansions;
mod exports;
mod fetched_runs;
mod git;
mod hints;
mod hooks;
pub(in crate::inputs) use hooks::{after_hooks, text_installs_hooks, text_runs_git};
mod alone;
mod inline;
mod jq_modules;
mod lex;
mod literals;
mod logs;
mod nested;
mod path_var;
mod patterns;
mod piped;
mod program_text;
mod programs;
mod project_text;
mod proven;
mod pytest_expr;
mod read_on;
mod read_only;
pub(in crate::inputs) use read_only::only_read;
mod refusals;
mod restored;
mod script_args;
mod script_writes;
mod scripts;
mod signatures;
mod subshell;
mod system;
mod system_files;
mod targets;
mod unmodelled;
mod unwrap;
mod values;
mod why;
pub(in crate::inputs) use why::{THROUGH_LINK, runs_unseen};
mod windows;
mod wording;
mod wrapped;
mod wrappers;
mod writers;
mod written;
use why::Why;

use super::Rules;
use super::moves::{
    CHANGES_DIRECTORY, Move, changes_directory_otherwise, directory_move, sets_errexit,
};
use lex::{Kind, Token};

pub(in crate::inputs) use carried::{Carried, Left, Placed};
pub(in crate::inputs) use env_files::mentions as mentions_env_file;
pub(in crate::inputs) use jq_modules::loads_module;
pub(in crate::inputs) use lex::numbers_replaced;
pub(in crate::inputs) use literals::literal_words;
pub(in crate::inputs) use refusals::{EarlierStep, after_earlier_step};
pub(crate) use refusals::{download_run, leaves_outside, refusal_hint};
pub(in crate::inputs) use restored::{Restore, restored_prefix};
pub(in crate::inputs) use script_args::script_arguments;
pub(in crate::inputs) use script_writes::{env_file_shapes, script_writes_read};
use wording::numbered;
pub(in crate::inputs) use wording::{climbs_out, download_outside};
pub(in crate::inputs) use writers::Made;
pub(in crate::inputs) use writers::runners::{
    Node, installs as installs_packages, name as package_name,
};

/// The variable that turns GitHub's old workflow commands (`::set-env`, `::add-path`) back on, so
/// any step's output can change later steps' `PATH` and environment (#532).
pub(in crate::inputs) const UNSECURE_COMMANDS: &str = "ACTIONS_ALLOW_UNSECURE_COMMANDS";
pub(in crate::inputs) use wrappers::exported_safe as wrapper_safe;

/// What the warning says of a package runner fetching a package the hash may not hold (#715):
/// the step walk refuses an `npx` of a package the project doesn't declare with it.
pub(in crate::inputs) fn package_download() -> &'static str {
    why::Why::PackageDownload.text()
}

/// Whether setting the variable `name` may change what a later command runs or where it looks:
/// `PATH`, a variable `cd` reads (`CDPATH`), one that runs a script at startup (`BASH_ENV`,
/// `ENV`), one the runner sets (`GITHUB_WORKSPACE`), an environment file (`GITHUB_ENV`), or one
/// that names a program another runs (`LD_PRELOAD`, `RUSTC_WRAPPER`). A plain step may set none
/// of them to an unknown value; a local action's input in a step's `env:` may set none at all.
pub(crate) fn variable_changes_commands(name: &str) -> bool {
    name == "PATH"
        || checks::DIRECTORY_VARIABLES.contains(&name)
        || checks::STARTUP_VARIABLES.contains(&name)
        || checks::RUNNER_VARIABLES.contains(&name)
        || env_files::ENV_FILES.contains(&name)
        || wrappers::names_a_program(name)
}

/// The moves of `text` (already [`super::guard::normalize`]d), ending with [`Move::End`], or
/// a single [`Move::Unreadable`] saying what the grammar doesn't read.
#[cfg(test)]
pub(in crate::inputs) fn strict_moves(text: &str, windows: bool, rules: &Rules) -> Vec<Move> {
    strict_moves_after(text, windows, rules, &mut Carried::default())
}

/// [`strict_moves`] for a step after others in its job: `outside` holds the names of files the
/// earlier steps wrote outside the project (`/tmp/build.log`), which a command here may not run
/// or point a program at, and gains the ones this step writes, and the directories a cache or
/// an artifact restored, which no word here may name.
pub(in crate::inputs) fn strict_moves_after(
    text: &str,
    windows: bool,
    rules: &Rules,
    outside: &mut Carried,
) -> Vec<Move> {
    match read(text, windows, rules, outside) {
        Ok(mut moves) => {
            if moves.last().is_some_and(|step| *step != Move::End) {
                moves.push(Move::End);
            }
            moves
        }
        Err((what, at)) => vec![Move::Unreadable(format!(
            "{what} (`{}`)",
            numbered(text, at)
        ))],
    }
}

/// What an `if` is reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Condition,
    Branch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    If(Stage),
    Subshell,
}

type Refusal = (Why, usize);

struct Parser<'a> {
    tokens: Vec<Token>,
    index: usize,
    moves: Vec<Move>,
    frames: Vec<Frame>,
    windows: bool,
    rules: &'a Rules,
    /// Files the step wrote, by name (`written`)
    written: Vec<String>,
    /// Files earlier steps of the job wrote outside the project, by name (`carried`)
    carried: Vec<String>,
    /// Directories outside the project a cache or an artifact restored into (`restored`)
    restored: &'a [String],
    /// An earlier step may have written anywhere outside the project (`Carried::foreign`).
    foreign: bool,
    /// Where artifacts from this run were downloaded (`Carried::artifacts`).
    artifacts: &'a [String],
    /// Temporary directories a needed job's artifact was downloaded into (`Carried::fetched`).
    fetched: &'a [String],
    /// Those a command other than an extraction named, which may have replaced them
    /// (`az storage blob download -f app.tar.gz`): no longer trusted, here or later (#579).
    tainted: Vec<String>,
    /// Files this step writes outside the project, by name, for the steps after it (`carried`)
    outside: Vec<String>,
    /// The globs each `compgen -G` lists (`Carried::listed`)
    listed: Vec<String>,
    /// The names the step's leading assignments give a value cigen sees (`values`, #564)
    values: std::collections::BTreeSet<String>,
    /// The write targets that climb above the step's directory (`Carried::climbs`)
    climbs: std::cell::RefCell<Vec<(usize, carried::Placed)>>,
    /// Where the step's symbolic links lead (`Carried::links`)
    links: Vec<String>,
    /// The links the step makes (`Carried::made`)
    made: Vec<Made>,
    /// A write cigen can't follow (`written`): to a target it can't see, or to a file a program
    /// reads without being told. After one, only a command that runs nothing may follow.
    unseen_write: Option<Why>,
    /// A command so far may have installed git hooks (`hooks.rs`).
    hooks: bool,
    /// A command of this step may install git hooks itself (`Carried::left`).
    installs_hooks: bool,
    /// The step wrote a file cigen can't name, for the steps after it (`Carried::unnamed`): where
    /// the first such write is.
    unnamed_write: Option<usize>,
    /// Functions the step defines, with how much it had written by then (`written`'s length,
    /// `unseen_write`): one called after a later write may run what it wrote.
    functions: Vec<(String, usize, Option<Why>)>,
    /// The scripts each function runs by path (`Placed::Script`, `Placed::Ran`), placed where
    /// it's called rather than where it's defined (#622).
    function_scripts: Vec<(String, Vec<carried::Placed>)>,
    /// Variables the step set, unexported, to a file that may be in the checkout (`exports`):
    /// exporting one later is refused.
    path_values: Vec<String>,
    /// Files under `$RUNNER_TEMP` this step emptied and wrote with what its own commands print,
    /// none a download, that a reader may read (`logs`).
    logs: Vec<String>,
    /// How many constructs around the command being read may not run it (after `&&` or `||`, in
    /// a loop or `case`, a function's body): a write there may not happen (`logs`).
    conditional: usize,
    /// Whether a download, or output cigen can't see (a function's), went into the pipeline
    /// being read: a log written further down it isn't one (`note_logs`).
    pipe_feeds: bool,
    /// The packages a runner here runs that it fetches unless the project installed them
    /// (`npx eslint`): the step walk checks that the project declares each (`Carried::packages`).
    packages: Vec<writers::runners::Node>,
    /// Bodies of loops counting over literal numbers: the name, and from where to where
    /// arithmetic on it is a number (`counters`).
    counters: Vec<(String, usize, usize)>,
    /// A command was sent to the background (`&`) and no `wait` came after: it may still be
    /// running, so a write now may come before what it runs.
    background: bool,
    /// Variables `export NAME` handed on before the step set them: a later `NAME=…` reaches
    /// every program after it.
    exported: Vec<String>,
    /// What the last plain command printed, when cigen saw all of it (`system::printed`), and
    /// the token after it: a `|` there hands it to the next command.
    printed: Option<(usize, String)>,
    /// What the pipe hands the command being read, when cigen saw all of it.
    piped: Option<String>,
    /// The token after the last plain command when it printed text cigen sees, as `printed`, and
    /// the project files it's the text of (`cat ci/hosts`, `project_text`).
    seen_output: Option<(usize, Vec<String>)>,
    /// The pipe hands the command being read such text, from these files (`seen_output`).
    piped_seen: Option<Vec<String>>,
    /// The command being read comes after a `|`, so its standard input is a pipe.
    after_bar: bool,
    /// An earlier command may have written into the project unseen (`Carried::opaque`).
    opaque: bool,
    /// The token after the last plain command when it printed a checklist of files outside the
    /// project (`proven::checklist`), as `printed`.
    checklist: Option<usize>,
    /// The pipe hands the command being read such a checklist.
    piped_checklist: bool,
    /// The token after the last plain command when it printed a download (`curl URL`,
    /// `wget -qO- URL`), as `printed`.
    downloaded: Option<usize>,
    /// The pipe hands the command being read such a download.
    piped_download: bool,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Kind> {
        self.tokens.get(self.index).map(|token| &token.kind)
    }

    fn at(&self) -> usize {
        self.tokens
            .get(self.index)
            .map_or(usize::MAX, |token| token.at)
    }

    /// A keyword at the current token, if it's an unquoted word.
    fn keyword(&self) -> Option<&str> {
        match self.peek() {
            Some(Kind::Word(word)) if word.literal => Some(word.text.as_str()),
            _ => None,
        }
    }

    fn skip_newlines(&mut self) {
        while self.peek() == Some(&Kind::Newline) {
            self.index += 1;
        }
    }
}

mod command;
mod deletes;
mod lists;
mod reading;
use reading::read;
#[cfg(test)]
mod tests;
