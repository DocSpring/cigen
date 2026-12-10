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
mod compound;
mod env_files;
mod expansions;
mod exports;
mod git;
mod hints;
mod hooks;
pub(in crate::inputs) use hooks::{text_installs_hooks, text_runs_git};
mod inline;
mod lex;
mod nested;
mod path_var;
mod patterns;
mod programs;
mod refusals;
mod restored;
mod subshell;
mod system;
mod targets;
mod unwrap;
mod vouched;
mod why;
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

pub(in crate::inputs) use env_files::mentions as mentions_env_file;
pub(in crate::inputs) use lex::numbers_replaced;
pub(in crate::inputs) use refusals::after_vouched_write;
pub(crate) use refusals::{after_vouched, refusal_hint};
pub(in crate::inputs) use restored::restored_prefix;
pub(in crate::inputs) use vouched::{changes_later_steps, writes_settings};
pub(in crate::inputs) use wording::climbs_out;
use wording::numbered;

/// The variable that turns GitHub's old workflow commands (`::set-env`, `::add-path`) back on, so
/// any step's output can change later steps' `PATH` and environment (#532).
pub(in crate::inputs) const UNSECURE_COMMANDS: &str = "ACTIONS_ALLOW_UNSECURE_COMMANDS";
pub(in crate::inputs) use wrappers::exported_safe as wrapper_safe;

/// What the steps read so far left for the ones after them: the names of files they wrote,
/// outside the project or in it (`carried`, #500), and the temporary directories a cache or an
/// artifact restored into (`restored`).
#[derive(Default)]
pub(in crate::inputs) struct Carried {
    pub names: Vec<String>,
    pub restored: Vec<String>,
    /// Project directories an artifact from this run downloaded into (`./`, `dist`): extracting
    /// an archive there writes what a needed job, whose hash is in this one's, put in it (#512).
    pub artifacts: Vec<String>,
    /// An earlier step wrote a file cigen can't name (`curl -o "$OUT"`): every later step reads
    /// as one after a write it can't follow, as within one step (#500).
    pub unnamed: bool,
    /// An earlier step may have installed git hooks (`pre-commit install`, `npm ci` running
    /// husky): a later git command that runs hooks runs what cigen didn't see (#533).
    pub hooks: bool,
    /// The globs a `compgen -G` in the step lists, top-level or in a substitution: the step
    /// walk takes them as the step's inputs (`steps::text`).
    pub listed: Vec<String>,
    /// A vouched step before this one couldn't be read (`vouched`): what it wrote outside the
    /// project is unknown, so every path outside it counts as one an earlier step wrote.
    pub unknown: bool,
    /// That step may have written project files too: later steps are refused as after it
    /// (`AfterVouchedWrite`), not after an unnamed write.
    pub vouched_write: bool,
    /// That step also named a file that sets later steps' environment (`$GITHUB_ENV`): every
    /// later step is refused, since cigen can't tell what runs in it.
    pub unknown_env: bool,
    /// The targets the step writes that climb above its directory (`cp a ../build/app`), each
    /// with the index of the move of the command that writes it: the step walk refuses the step
    /// when one leaves the project from a directory that command may run in (#551).
    pub climbs: Vec<(usize, String)>,
    /// Where each symbolic link the step makes with `ln -s` leads, as its directory joined to
    /// its text (`a/b/up/../outdir`): the step walk refuses a `..` in one after a link, which
    /// leads back from the link's target, not from its name (#551 review).
    pub links: Vec<String>,
    /// The symbolic links the step makes, as written: links for the rest of the job (#560 review).
    pub made: Vec<String>,
    /// Every link the job made so far, as a project path: a path through one is refused.
    pub made_links: std::collections::BTreeSet<String>,
    /// A file an earlier step named mentions `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV`: a
    /// script it ran may have changed later steps' `PATH` or environment where cigen can't read
    /// it, so every later step reads as after an unseen write (#523).
    pub env_file: bool,
}

/// Whether setting the variable `name` may change what a later command runs or where it looks:
/// `PATH`, a variable `cd` reads (`CDPATH`), one that runs a script at startup (`BASH_ENV`,
/// `ENV`), one the runner sets (`GITHUB_WORKSPACE`), an environment file (`GITHUB_ENV`), or one
/// that names a program another runs (`LD_PRELOAD`, `RUSTC_WRAPPER`). A plain step may set none
/// of them to an unknown value; a local action's input in a step's `env:` may set none at all.
pub(in crate::inputs) fn variable_changes_commands(name: &str) -> bool {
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
    if outside.unknown_env {
        return Err((Why::AfterVouchedEnv, 0));
    }
    let tokens = lex::tokens(text, windows)?;
    if windows {
        windows::single_plain_command(&tokens)?;
    }
    let mut parser = Parser {
        tokens,
        index: 0,
        moves: Vec::new(),
        frames: Vec::new(),
        windows,
        rules,
        written: Vec::new(),
        carried: outside.names.clone(),
        vouched: outside.unknown,
        restored: &outside.restored,
        artifacts: &outside.artifacts,
        tainted: Vec::new(),
        outside: Vec::new(),
        listed: Vec::new(),
        climbs: Default::default(),
        links: Vec::new(),
        made: Vec::new(),
        unseen_write: (outside.vouched_write.then_some(Why::AfterVouchedWrite))
            .or(outside.unnamed.then_some(Why::AfterUnnamedStep))
            .or(outside.env_file.then_some(Why::AfterScriptEnv)),
        unnamed_write: false,
        hooks: outside.hooks,
        functions: Vec::new(),
        path_values: Vec::new(),
        background: false,
        exported: Vec::new(),
        printed: None,
        piped: None,
    };
    parser.list()?;
    if parser.index < parser.tokens.len() {
        return Err((Why::OutOfPlace, parser.at()));
    }
    outside.listed.extend(parser.listed);
    let tainted = parser.tainted;
    outside.climbs.extend(parser.climbs.into_inner());
    outside.links.extend(parser.links);
    outside.made.extend(parser.made);
    outside.unnamed |= parser.unnamed_write;
    outside.hooks |= parser.hooks;
    // A file written in the project is carried too: a later step that runs it (`sh out.sh`
    // after `curl … > out.sh`) runs what cigen didn't see (#500).
    for name in parser.outside.into_iter().chain(parser.written) {
        if !outside.names.contains(&name) {
            outside.names.push(name);
        }
    }
    let moves = parser.moves;
    outside
        .artifacts
        .retain(|archive| !tainted.contains(archive));
    Ok(moves)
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
    /// A vouched step before this one couldn't be read: any path outside the project may be one it
    /// wrote (`vouched`)
    vouched: bool,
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
    made: Vec<String>,
    /// A write cigen can't follow (`written`): to a target it can't see, or to a file a program
    /// reads without being told. After one, only a command that runs nothing may follow.
    unseen_write: Option<Why>,
    /// A command so far may have installed git hooks (`hooks.rs`).
    hooks: bool,
    /// The step wrote a file cigen can't name, for the steps after it (`Carried::unnamed`).
    unnamed_write: bool,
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
