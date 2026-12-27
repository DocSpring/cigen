//! Why the strict grammar refuses a step: one variant for each reason, with the text the warning
//! gives and the hint that names a spelling it reads ([`super::hints`]). A new reason is a new
//! variant, so it can't go without a hint or the test that shows the hint's spelling is read.

/// The texts of what cigen knows runs a file it never saw: one an earlier step or the same one
/// wrote, a temporary directory's, a link's target, what a pipe hands a program. Such a refusal
/// makes the job run every time even under `strict_inputs: false` (#626): it's no text cigen
/// can't read, but a run cigen knows of.
pub(in crate::inputs) const THROUGH_LINK: &str = "a path through a symbolic link the job made";

/// The reasons that say a step runs a file cigen never saw.
pub(super) const RUNS: [Why; 6] = [
    Why::RunsWritten,
    Why::RunsTemporary,
    Why::NamesRestored,
    Why::RunsAfterForeign,
    Why::PipeRuns,
    Why::DownloadRuns,
];

/// The reasons that say a step runs or installs what a server hands it at run time, which no pin
/// in the step fixes: the ones a remote action's steps are checked for (#926).
pub(super) const DOWNLOADS: [Why; 3] = [
    Why::DownloadRuns,
    Why::UnlistedDownload,
    Why::PackageDownload,
];

/// Whether `why` should be the reason a step gives in place of `before`, an earlier refusal of
/// the same step: the first that `strict_inputs: false` never sets aside, unless a later one is a
/// download ([`DOWNLOADS`]), which a remote action's check looks for (#926).
pub(super) fn rather(why: Why, before: Option<Why>) -> bool {
    match before {
        None => never_aside(why),
        Some(before) => DOWNLOADS.contains(&why) && !DOWNLOADS.contains(&before),
    }
}

/// The reasons that say a step leaves outside the project, or where cigen can't tell, what can
/// differ between runs with the same hash (#564, #667): a download or an in-place edit, or an
/// `awk` program's write to a path cigen doesn't read (#610).
pub(super) const LEAVES_OUTSIDE: [Why; 8] = [
    Why::DownloadOutside,
    Why::PackageDownload,
    Why::SubmoduleRemote,
    Why::EditOutside,
    Why::UnseenTarget,
    Why::UnseenContent,
    Why::UnlistedDownload,
    Why::AwkWrite,
];

/// Whether `why` is one `strict_inputs: false` never sets aside ([`RUNS`], [`LEAVES_OUTSIDE`]):
/// the reason a step gives when any part of it has one (`read_on`).
pub(super) fn never_aside(why: Why) -> bool {
    RUNS.contains(&why) || LEAVES_OUTSIDE.contains(&why)
}

/// Whether the refusal `why` says the step runs a file cigen never saw ([`THROUGH_LINK`]).
pub(in crate::inputs) fn runs_unseen(why: &str) -> bool {
    RUNS.iter().any(|known| why.contains(known.text()))
        || why.contains(THROUGH_LINK)
        || why.contains(crate::inputs::steps::RUNS_WRITTEN_ACTION)
}

/// Defines [`Why`], its text and the list of every variant.
macro_rules! reasons {
    ($($name:ident => $text:literal,)*) => {
        /// Why the grammar refuses a step.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(super) enum Why {
            $($name,)*
        }

        impl Why {
            /// Every reason.
            pub(super) const ALL: &'static [Why] = &[$(Why::$name,)*];

            /// What the warning says the grammar refused.
            pub(super) fn text(self) -> &'static str {
                match self {
                    $(Why::$name => $text,)*
                }
            }
        }
    };
}

reasons! {
    Eval => "`eval`",
    InvokeExpression => "`Invoke-Expression`",
    Enable => "`enable`",
    Exec => "`exec`",
    Fc => "`fc`",
    FindRuns => "`find` running a program on what it finds",
    FindDeletesUnconfined => "`find -delete` that may reach outside where it starts",
    History => "`history`",
    Kill => "`kill`",
    Let => "`let`",
    Mapfile => "`mapfile`",
    Readarray => "`readarray`",
    SetExpansion => "`set` with an expansion",
    Shopt => "`shopt`",
    XargsRuns => "`xargs` running a program that may run what it reads",
    PipeBoth => "`|&`",
    WindowsUnreadable => "a PowerShell or cmd script cigen can't read",
    WindowsLines => "a PowerShell or cmd script of more than one command",
    BangAfterTime => "a `!` after `time` in a pipeline or after `!`",
    AnsiQuote => "a `$'…'` or `$\"…\"` quote",
    WindowsSingleQuote => "a `$`, `\\` or backtick in single quotes",
    Call => "a `call`",
    CaseFallsThrough => "a `case` branch that falls through",
    Case => "a `case` cigen can't read",
    CasePattern => "a `case` pattern cigen can't read",
    Select => "a `select` loop",
    SetLongOption => "a `set -o` option cigen doesn't read",
    SetOption => "a `set` option cigen doesn't read",
    SortRuns => "a `sort` option that runs a program",
    JqModule => "a `jq` library path or a program that may load a module (`import`, `include`, `modulemeta`), which cigen doesn't follow",
    GoModfile => "`go` with `-modfile`, which reads another `go.mod` and the `go.sum` beside it",
    TeeUnseen => "a `tee` target cigen can't see",
    Trap => "a `trap`",
    Group => "a `{ }` group cigen can't read",
    GroupNeverEnds => "a `{ }` group that never ends",
    Tilde => "a `~` other than `~/`",
    BackslashEscape => "a backslash escape",
    BackslashInDoubleQuotes => "a backslash in double quotes",
    Brace => "a brace expansion",
    BraceBesideExpansion => "a brace expansion beside an expansion or in an assignment",
    BraceInRedirection => "a brace expansion in a redirection",
    BraceNotLiteral => "a brace expansion other than literal alternatives (`{a,b}`)",
    BuildAfterWrite => "a build tool after a write: a committed build file may include what the step wrote",
    CarriageReturn => "a carriage return",
    MoveInLoop => "a change of directory or `set` inside a loop, `case`, group or function",
    PathChange => "a change to `PATH` that may name a project directory",
    RunnerVariable => "a change to a variable the runner sets",
    Character => "a character cigen doesn't read in a word",
    GitCluster => "a cluster of git options cigen doesn't read",
    AfterCopy => "a command after a copy, link, move, download or extracted archive",
    AfterHooksInstalled => "a git command after a command that may install git hooks (`pre-commit install`, `npm ci`)",
    AfterScriptEnv => "a command after an earlier step ran a file that writes `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV`",
    PipeRuns => "a command after a pipe that may run what it reads",
    DownloadRuns => "a download piped into a command that may run it",
    ChecksumFiles => "a checksum check of a checklist's files, which cigen doesn't hash",
    SignatureData => "a signature check that finds its data file from the signature's name, which cigen doesn't hash",
    AfterUnnamedStep => "a command after an earlier step wrote a file cigen can't name (a clone, a download by URL, an extraction or a directory copy)",
    AfterWrite => "a command after a write to a file a program may read (anything but a log or report in the project)",
    AfterInline => "a command after an inline program that writes a file (`sed -i`, `awk` with a `>`)",
    Command => "a command cigen can't read",
    Builtin => "a command run through `builtin`",
    CommandBuiltin => "a command run through `command`",
    SubstitutionAfterWrite => "a command substitution after a write",
    Substitution => "a command substitution cigen can't read",
    CommandWord => "a command word cigen can't read",
    Coprocess => "a coprocess",
    ConfigDirectory => "a write, copy, link, move or edit in a directory that configures a program (`.git`, `.cargo`)",
    DatabaseRuns => "a database client's option or command that may run a program or write a file (`\\!`, `.shell`, `COPY`, `-o`)",
    RunsWritten => "a file the step wrote, run or read by a command that may run it",
    RunsTemporary => "a script run from a temporary directory, which an earlier step, a cache or an artifact may have filled with files cigen never saw",
    NamesRestored => "a path under a directory outside the project a cache or an artifact restored, which holds files cigen never saw",
    RunsAfterForeign => "a path outside the project, named by a program other than a file utility after a step that may have written anywhere there (an action cigen doesn't model, a cache it can't place, a CircleCI `restore_cache` or orb step) from files cigen never saw",
    SystemSettings => "a write outside the project, where a program may run or read it in a later step (`/etc/apt/…`, `/usr/local/bin/…`, `~/.bashrc`), of content cigen didn't see or doesn't allow",
    FunctionAfterWrite => "a function called after a write it may run",
    Function => "a function cigen can't read",
    FunctionNamedTrusted => "a function named like a command cigen trusts",
    FunctionBody => "a function whose body isn't a `{ }` group",
    FunctionKeyword => "a function written with `function`",
    GitBefore => "a git option before its subcommand that cigen doesn't read",
    GitOptionRuns => "a git subcommand or option that runs a program or installs hooks (`--template`, `--upload-pack`, `rebase -x`)",
    GitSubcommand => "a git subcommand cigen doesn't read",
    OptionRuns => "an option cigen doesn't read, which may run a program (`tar --to-command`, `rsync -e`, `ssh -o ProxyCommand`)",
    PowerShellCommand => "PowerShell's `-Command`, which cigen doesn't read",
    GitConfigOption => "a `git config` option cigen doesn't read",
    CmakeCommand => "a `cmake -E` command cigen doesn't read",
    ManagerOptionRuns => "a package manager's or build tool's option that runs a program (`go test -exec`, `cargo --config`)",
    GitSettingRuns => "a git setting that may run a program (`core.hooksPath`, `alias.*`, a pager)",
    HereDoc => "a here-doc",
    HereString => "a here-string",
    OutOfPlace => "a keyword or `)` out of place",
    KeywordOutOfPlace => "a keyword out of place",
    Loop => "a loop cigen can't read",
    CompoundInPipe => "a loop, `case` or group in a pipeline or after `!`",
    Move => "a move cigen doesn't follow",
    MoveInBackground => "a move or `exit` sent to the background",
    MoveInPipe => "a move, `set` or `exit` in a pipeline or after `!`",
    ParameterOperator => "a parameter expansion with an operator",
    BuiltPath => "a path built from a variable",
    UnseenContent => "a write of text cigen can't see to a file outside the project, which may differ on each run",
    UnseenTarget => "a file changed at a path built from a value cigen can't see, which may name another file on each run",
    DownloadOutside => "a download to a file outside the project, whose content may differ on each run",
    SubmoduleRemote => "a submodule moved past its pin (`--remote`, or a `foreach` command such as `git pull`), to a commit no file in the commit holds",
    UnlistedDownload => "a download by a program cigen doesn't model, given a URL and a place to write it",
    PackageDownload => "a package runner fetching a package at whatever version the registry has (`pnpm dlx`, `uvx`, or `npx` of a package the project doesn't declare)",
    EditOutside => "an in-place edit of a file outside the project, whose copy on the runner cigen doesn't hash",
    PipeBesideMove => "a pipe beside a move",
    ProcessSubstitution => "a process substitution",
    ScriptList => "a program that runs a list of scripts",
    QuoteNeverCloses => "a quote that never closes",
    QuotedMove => "a quoted command that changes directory",
    RedirectionTarget => "a redirection with no target",
    WindowsScript => "a script that may change directory",
    Source => "a sourced script",
    StartupVariable => "a startup file variable (`BASH_ENV`, `ENV`) or shell setting",
    SubshellInPipe => "a subshell in a pipeline or after `!`",
    SubshellNeverEnds => "a subshell that never ends",
    Unseen => "a value cigen can't see where it may name a script",
    CdVariable => "a variable `cd` reads",
    CheckoutVariable => "a variable a program reads set to a file that may be in the checkout",
    ProgramVariable => "a variable naming a program another one runs",
    WorkflowCommand => "a workflow command that changes `PATH` or the environment",
    WrapperOption => "a wrapper's option cigen doesn't read",
    EnvFile => "a write to `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` cigen can't read",
    BackgroundWrite => "a write while a command sent to the background may still run (add `wait` first)",
    If => "an `if` cigen can't read",
    IfInPipe => "an `if` in a pipeline or after `!`",
    Alias => "an alias",
    ArithmeticBracket => "an arithmetic `$[ ]`",
    ArithmeticCommand => "an arithmetic command",
    Arithmetic => "an arithmetic expansion",
    ExpressionInSingleQuotes => "an expression in single quotes",
    Expression => "an expression other than `github.workspace` or `runner.workspace`",
    ExpressionNeverCloses => "an expression that never closes",
    Inline => "an inline program, which may run a script cigen can't see (move it into a script file the step names)",
    AwkWrite => "an `awk` program that writes a file (`print > \"f\"`), whose path cigen doesn't read",
    Integer => "an integer variable, whose assignments are arithmetic",
    DirectoryOption => "another command's directory option",
    ArithmeticUnseen => "arithmetic on a value cigen can't see",
    ShellText => "text a shell runs that cigen can't read",
    Whitespace => "whitespace other than spaces, tabs and newlines",
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.text())
    }
}
