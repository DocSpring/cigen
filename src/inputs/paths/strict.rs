//! Every step's script is placed only if this small grammar reads all of it. It reads plain
//! commands and words, simple quotes, `;`, `&`, `&&`, `||`, newlines, comments, pipes of
//! commands that don't move, `if … fi`, subshells, redirections, `set -e` and `exit`, and `cd`,
//! `pushd` and `popd` with literal arguments; and loops, `case`, `{ }` groups and functions that
//! don't move (see `compound`). Anything else is an error, so whatever the grammar can't read
//! costs a run, never a skip.

mod background;
mod built;
mod carried;
mod checks;
mod checksums;
mod compound;
mod env_files;
mod expansions;
mod exports;
mod git;
mod hints;
mod hooks;
pub(in crate::inputs) use hooks::{after_hooks, text_installs_hooks, text_runs_git};
mod alone;
mod inline;
mod lex;
mod nested;
mod path_var;
mod patterns;
mod piped;
mod programs;
mod proven;
mod read_on;
mod refusals;
mod restored;
mod subshell;
mod system;
mod targets;
mod unwrap;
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

pub(in crate::inputs) use carried::{Carried, Left};
pub(in crate::inputs) use env_files::mentions as mentions_env_file;
pub(in crate::inputs) use lex::numbers_replaced;
pub(crate) use refusals::refusal_hint;
pub(in crate::inputs) use refusals::{EarlierStep, after_earlier_step};
pub(in crate::inputs) use restored::restored_prefix;
pub(in crate::inputs) use wording::climbs_out;
use wording::numbered;
pub(in crate::inputs) use writers::Made;

/// The variable that turns GitHub's old workflow commands (`::set-env`, `::add-path`) back on, so
/// any step's output can change later steps' `PATH` and environment (#532).
pub(in crate::inputs) const UNSECURE_COMMANDS: &str = "ACTIONS_ALLOW_UNSECURE_COMMANDS";
pub(in crate::inputs) use wrappers::exported_safe as wrapper_safe;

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

fn read(
    text: &str,
    windows: bool,
    rules: &Rules,
    outside: &mut Carried,
) -> Result<Vec<Move>, Refusal> {
    let (tokens, single) = read_on::tokens(text, windows, rules, outside)?;
    let mut parser = Parser {
        tokens,
        index: 0,
        moves: Vec::new(),
        frames: Vec::new(),
        windows,
        rules,
        written: Vec::new(),
        carried: outside.names.clone(),
        restored: &outside.restored,
        artifacts: &outside.artifacts,
        tainted: Vec::new(),
        outside: Vec::new(),
        listed: Vec::new(),
        climbs: Default::default(),
        links: Vec::new(),
        made: Vec::new(),
        unseen_write: (outside.unnamed.then_some(Why::AfterUnnamedStep))
            .or(outside.env_file.then_some(Why::AfterScriptEnv)),
        unnamed_write: None,
        hooks: outside.hooks,
        installs_hooks: false,
        functions: Vec::new(),
        path_values: Vec::new(),
        background: false,
        exported: Vec::new(),
        printed: None,
        piped: None,
        checklist: None,
        piped_checklist: false,
    };
    // A refusal stands, but what the rest of the step leaves is still carried (`read_on`).
    let mut refusal = single
        .or_else(|| parser.list().err())
        .or_else(|| (parser.index < parser.tokens.len()).then(|| (Why::OutOfPlace, parser.at())));
    if refusal.is_some() {
        // A later run of what cigen never saw is the reason given (#626).
        refusal = parser.read_on(single.is_none()).or(refusal);
    }
    outside.listed.extend(parser.listed);
    let tainted = parser.tainted;
    outside.climbs.extend(parser.climbs.into_inner());
    outside.links.extend(parser.links);
    outside.made.extend(parser.made);
    if let Some(at) = parser.unnamed_write {
        let line = numbered(text, at);
        if !outside.unnamed {
            outside.unnamed = true;
            outside.unnamed_line = Some(line.clone());
        }
        outside.left.unnamed = true;
        outside.left.unnamed_line.get_or_insert(line);
    }
    outside.hooks |= parser.hooks;
    outside.left.hooks |= parser.installs_hooks;
    // A file written in the project is carried too: a later step that runs it (`sh out.sh`
    // after `curl … > out.sh`) runs what cigen didn't see (#500).
    for name in parser.outside.into_iter().chain(parser.written) {
        if !outside.names.contains(&name) {
            outside.names.push(name);
        }
    }
    let moves = parser.moves;
    // An archive tainted before or after a refusal is tainted for later steps (`read_on`).
    outside
        .artifacts
        .retain(|archive| !tainted.contains(archive));
    match refusal {
        Some(refusal) => Err(refusal),
        None => Ok(moves),
    }
}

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
    /// Temporary directories a cache or an artifact restored into (`restored`)
    restored: &'a [String],
    /// Where artifacts from this run were downloaded (`Carried::artifacts`).
    artifacts: &'a [String],
    /// Those a command other than an extraction named, which may have replaced them
    /// (`az storage blob download -f app.tar.gz`): no longer trusted, here or later (#579).
    tainted: Vec<String>,
    /// Files this step writes outside the project, by name, for the steps after it (`carried`)
    outside: Vec<String>,
    /// The globs each `compgen -G` lists (`Carried::listed`)
    listed: Vec<String>,
    /// The write targets that climb above the step's directory (`Carried::climbs`)
    climbs: std::cell::RefCell<Vec<(usize, String)>>,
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
    /// Variables the step set, unexported, to a file that may be in the checkout (`exports`):
    /// exporting one later is refused.
    path_values: Vec<String>,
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
    /// The token after the last plain command when it printed a checklist of files outside the
    /// project (`proven::checklist`), as `printed`.
    checklist: Option<usize>,
    /// The pipe hands the command being read such a checklist.
    piped_checklist: bool,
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
#[cfg(test)]
mod tests;
