//! Why the strict grammar refuses a step: one variant for each reason, with the text the warning
//! gives and the hint that names a spelling it reads ([`super::hints`]). A new reason is a new
//! variant, so it can't go without a hint or the test that shows the hint's spelling is read.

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
    ChecksumFiles => "a checksum check of a checklist's files, which cigen doesn't hash",
    AfterVouchedWrite => "a command that may run something after a vouched step cigen couldn't read, which may have written project files (a vouch covers its own step, not what it leaves behind)",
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
    RunsTemporary => "a script run from a temporary directory (`sh /tmp/d/x.sh`), which an earlier step, a cache or an artifact may have filled with files cigen never saw",
    AfterVouched => "a path outside the project after a vouched step cigen couldn't read, which may have written it",
    AfterVouchedEnv => "a step after a vouched step cigen couldn't read that names `$GITHUB_ENV`, `$GITHUB_PATH`, `$BASH_ENV` or a workflow command (`::add-path::`, `::set-env::`), which may change what runs here",
    NamesRestored => "a path under a temporary directory a cache or an artifact restored (`/tmp/d` from `actions/cache`), which holds files cigen never saw",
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
    UnlistedDownload => "a download by a program cigen doesn't model, given a URL and a place to write it",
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
    Expression => "an expression other than `github.workspace`",
    ExpressionNeverCloses => "an expression that never closes",
    Inline => "an inline program, which may run a script cigen can't see (move it into a script file the step names)",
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
