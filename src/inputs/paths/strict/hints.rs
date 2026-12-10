//! What to write instead, for each reason the grammar refuses a step: the advice `cigen generate`
//! gives when a job always runs. Each hint ends with an example in backticks, a spelling the
//! grammar reads, which the tests run as a step to show it's accepted (`tests/hints.rs`).

use super::why::Why;

const SCRIPT: &str = "Move these commands into a script file the step runs by name, and add the files it runs or \
                      reads to the job's `inputs`: cigen hashes the script's text, not what it runs, as in \
                      `bash ci/step.sh`.";

const BASH: &str =
    "Use `shell: bash` and run a script file the step names, as in `bash ci/step.sh`.";

const UNSEEN: &str = "Name each script literally, or move the logic into a script file the step names: a variable, a \
                      command's output, a template or a glob may stand only in `echo`, `printf`, `test`, an \
                      assignment or an output redirection, as in `sh tools/build.sh`.";

const UNCLOSED: &str = "Close it on the same line, as in `echo 'a b'`.";

const BRACES: &str =
    "Write the words out, as in `tar --exclude='*.br' --exclude='*.gz' -czf out.tgz src`.";

const GIT_SETTING: &str = "Commit what the setting would run, or set only settings that run nothing (`user.name`, \
                           `user.email`, `safe.directory`): `core.hooksPath`, an alias, a pager or a helper makes git \
                           run a program cigen can't see, as in `git -c advice.detachedHead=false checkout main`.";

const GITHUB_ENV: &str = "Use `$GITHUB_PATH` or `$GITHUB_ENV` with plain `NAME=value` lines cigen can read: \
                          `::add-path::`, `::set-env::` and other writes change what later steps run without cigen \
                          seeing it, as in `echo \"MODE=ci\" >> \"$GITHUB_ENV\"`.";

const PIPE: &str = "Only a program that reads without running anything (`cat`, `grep`, `jq`, `tee` and the like) may \
                    read a pipe. A script fetched and piped into a shell (`curl … | sh`) is an input cigen can't \
                    hash: download a pinned file, check its checksum and run it, or run a script from the \
                    repository, as in `make 2>&1 | tee build.log`.";

const EXPRESSION: &str = "Pass the value in through the step's `env:` and use the variable where it can't name a \
                          script, as in `echo \"$SHA\"`.";

const MOVE: &str = "`cd` to a path written out, as in `cd tools`.";

impl Why {
    /// What to write instead, ending with a spelling the grammar reads.
    pub(super) fn hint(self) -> &'static str {
        match self {
            Why::WindowsUnreadable
            | Why::WindowsLines
            | Why::WindowsScript
            | Why::WindowsSingleQuote
            | Why::InvokeExpression
            | Why::Call => BASH,
            Why::AfterWrite => {
                "Write logs and reports to a `.log`, `.out`, `.csv`, `.html` or `.md` file in the project, or to \
                 `$GITHUB_OUTPUT` or `$GITHUB_STEP_SUMMARY`; commit any other file instead of writing it (a \
                 program can read it without being told: `make` a `Makefile`, git `.git/config`); or put the write \
                 in a step of its own after the others, or with the commands after it in a script file the step \
                 names and the files they read in the job's `inputs` (cigen hashes only the script's text), as in \
                 `bash ci/step.sh`."
            }
            Why::AfterCopy | Why::AfterUnnamedStep => {
                "Put the copy, download or extraction in a step of its own after the others, commit what it makes, \
                 or move it and the commands after it into a script file the step names, with what it copies or \
                 runs in the job's `inputs` (cigen hashes only the script's text): cigen can't tell what a program \
                 runs from what it brings in, as in `bash ci/step.sh`."
            }
            Why::AfterHooksInstalled => {
                "Run the git command before the hooks are installed, or after an install that runs no scripts \
                 (`npm ci --ignore-scripts`), or skip them with `git commit --no-verify` where the hooks don't matter, or put \
                 the hook files in the job's `inputs` and move both into a script file the step names, as in \
                 `bash ci/step.sh`."
            }
            Why::AfterScriptEnv => {
                "Move the `$GITHUB_PATH` or `$GITHUB_ENV` line out of the script into the step, where cigen reads \
                 it, and keep what it adds outside the project, or run the commands that need it from the same \
                 script, with the files they read in the job's `inputs`, as in `bash ci/step.sh`."
            }
            Why::AfterInline => {
                "Put the `sed`, `awk` or one-line program in a step of its own after the others, or move it into \
                 a script file the step names, with the files it reads in the job's `inputs`: it can write a file a \
                 later command runs, as in `bash ci/step.sh`."
            }
            Why::SubstitutionAfterWrite => {
                "Run the command substitution before the write, as in `echo \"$(git rev-parse HEAD)\" > out.log`."
            }
            Why::RunsWritten => {
                "Commit the script and name it in the step, instead of writing it and running it there, as in \
                 `sh tools/build.sh`."
            }
            Why::RunsTemporary => {
                "Run the script from the project, never a copy of it in a temporary directory: cigen hashes a \
                 committed script, as in `sh tools/build.sh`."
            }
            Why::NamesRestored => {
                "Restore the cache or artifact into the project, or run what the step needs from committed files: \
                 cigen hashes a committed script, as in `sh tools/build.sh`."
            }
            Why::SystemSettings => {
                "Write system settings with `printf` or `echo` of text written out, piped into `tee` (with `sudo` if \
                 needed) with no other input: cigen reads that text and allows settings that run nothing. Any other \
                 write outside the project (a copy into `/etc/apt/` or `/usr/local/bin/`, a home dotfile) is refused, \
                 since a later step may run what it wrote; write files in the project, under `/tmp` or `$RUNNER_TEMP`, \
                 as in `echo 'deb http://archive.example.com/ubuntu noble main' | sudo tee /etc/apt/sources.list.d/a.list`."
            }
            Why::FunctionAfterWrite => {
                "Write the files before defining the function, as in `echo x > out.log; f() { cat out.log; }; f`."
            }
            Why::BuildAfterWrite => {
                "Run the build before the write, as in `make; echo done > out.log`."
            }
            Why::QuoteNeverCloses
            | Why::SubshellNeverEnds
            | Why::ExpressionNeverCloses
            | Why::GroupNeverEnds => UNCLOSED,
            Why::Brace
            | Why::BraceBesideExpansion
            | Why::BraceInRedirection
            | Why::BraceNotLiteral => BRACES,
            Why::GitSettingRuns | Why::GitCluster => GIT_SETTING,
            Why::GitBefore => {
                "Run git without `--git-dir`, `--work-tree`, `--exec-path` or `--namespace`, which point it at \
                 files cigen doesn't hash, and `cd` into the repository instead, as in `cd vendor/lib && git status`."
            }
            Why::GitOptionRuns => {
                "Leave out the option that runs a program, and put what it runs in a script file the step names, \
                 as in `git clone https://github.com/owner/repo.git`."
            }
            Why::GitSubcommand => {
                "Use a git subcommand that runs nothing it's given, or move the command into a script file the step \
                 names, as in `git log --oneline`."
            }
            Why::OptionRuns => {
                "Leave out the option that runs a program, or move the command into a script file the step names, \
                 as in `tar -czf out.tgz src`."
            }
            Why::GitConfigOption => {
                "Spell `git config`'s options in full from its own list, as in `git config --global user.name ci`."
            }
            Why::CmakeCommand => {
                "Use a `cmake -E` command that runs nothing (`make_directory`, `remove`, `echo`), or move the command \
                 into a script file the step names."
            }
            Why::ManagerOptionRuns => {
                "Drop the option that runs a program, or move the command into a script file the step names, as in \
                 `sh ci/test.sh`."
            }
            Why::PowerShellCommand => {
                "Put the PowerShell in a script file the step runs by name, as in `pwsh ci/step.ps1`."
            }
            Why::EnvFile | Why::WorkflowCommand => GITHUB_ENV,
            Why::AfterVouched => {
                "Vouch for this step too, if the earlier one leaves it nothing to run there, or name the path only \
                 to read or print it, as in `cat /tmp/report.log`."
            }
            Why::AfterVouchedWrite => {
                "Vouch for this step too, if what the vouched step before it leaves behind changes nothing it runs, \
                 or move it before the vouched step; a command that only reads or prints still may follow, as in \
                 `cat build.log`."
            }
            Why::AfterVouchedEnv => {
                "Vouch for this step too, if what the earlier one sets changes nothing it runs, or move the \
                 environment write into a step cigen reads, as in `echo \"MODE=ci\" >> \"$GITHUB_ENV\"`."
            }
            Why::PipeRuns => PIPE,
            Why::PipeBoth => "Write `2>&1 |`, as in `make 2>&1 | tee build.log`.",
            Why::TeeUnseen => "Name the file `tee` writes, as in `make 2>&1 | tee build.log`.",
            Why::Builtin | Why::CommandBuiltin => {
                "Run the program by its name, as in `cargo test`."
            }
            Why::SetExpansion | Why::SetOption | Why::SetLongOption => {
                "Write the options out, as in `set -euo pipefail`."
            }
            Why::AnsiQuote => {
                "Use `printf`, which reads escapes itself, as in `printf 'a\\tb\\n'`."
            }
            Why::FunctionKeyword => {
                "Write it as `name() { … }`, as in `check() { cargo test; }; check`."
            }
            Why::FunctionNamedTrusted => {
                "Give the function a name of its own, as in `run_checks() { cargo test; }; run_checks`."
            }
            Why::SortRuns => "Sort without a program option, as in `sort -u list.txt`.",
            Why::GoModfile => "Use the module's own `go.mod`, as in `go test ./...`.",
            Why::Tilde => {
                "Write the path from the project, or the home directory as `~/`, as in `sh tools/check.sh`."
            }
            Why::BackslashEscape | Why::Character => {
                "Quote the word instead, as in `echo 'a b' 'c#d'`."
            }
            Why::BackslashInDoubleQuotes => {
                "Keep the quoted text on one line, as in `echo \"a b\"`."
            }
            Why::CarriageReturn | Why::Whitespace => {
                "Use plain spaces and LF line endings, as in `echo a b`."
            }
            Why::PathChange => {
                "Run the script by its path: only runner directories (`$HOME/…`, `$RUNNER_TEMP/…`, an absolute path \
                 under a system or home directory, never the checkout's `work` or `_work`) may join `PATH`, as in \
                 `PATH=\"$HOME/.cargo/bin:$PATH\"`."
            }
            Why::RunnerVariable => {
                "Use your own variable name: cigen reads `$GITHUB_WORKSPACE`, `$RUNNER_TEMP` and GitHub's output \
                 files as the runner sets them, as in `OUT=dist; echo \"$OUT\"`."
            }
            Why::Unseen | Why::CommandWord | Why::BuiltPath => UNSEEN,
            Why::ScriptList => "Run each script by name, as in `bash ci/a.sh && bash ci/b.sh`.",
            Why::DownloadOutside => {
                "Download into the project or `/tmp`, and commit what a later step reads, as in \
                 `curl -sSLo /tmp/tool.tgz https://example.com/tool.tgz`."
            }
            Why::EditOutside => {
                "Write the file whole from text cigen reads, or commit it and copy it into place, as in \
                 `printf 'registry=https://registry.npmjs.org/\\n' > .npmrc`."
            }
            Why::UnseenContent => {
                "Write literal text, or text from a file the project holds, as in \
                 `echo '127.0.0.1 db.local' | sudo tee -a /etc/hosts`."
            }
            Why::UnseenTarget => {
                "Write the path out, or one under `$HOME` or `$RUNNER_TEMP`: a variable, a command's output or a \
                 glob outside the project may name a different file on each run, as in `rm -rf ~/.cache/pip`."
            }
            Why::ConfigDirectory => {
                "Commit the file where git or cargo reads it, rather than copying, linking or editing it into \
                 `.git` or `.cargo` in the step, as in `cargo build`."
            }
            Why::DatabaseRuns => "Keep the client to queries, as in `psql -c 'select 1'`.",
            Why::HereDoc | Why::HereString => {
                "Write the text with `printf`, as in `printf 'a\\nb\\n' > notes.txt`."
            }
            Why::Move | Why::QuotedMove | Why::CdVariable => MOVE,
            Why::MoveInBackground => {
                "Send only a command that stays put to the background, as in `make serve &`."
            }
            Why::ParameterOperator => {
                "Use a plain expansion or a default, as in `echo \"${MODE:-ci}\"`."
            }
            Why::ProcessSubstitution => "Compare files directly, as in `diff a.txt b.txt`.",
            Why::ProgramVariable => {
                "Set it to a program by name or one outside the checkout, and run a project script by its path in \
                 the step instead, as in `RUSTC_WRAPPER=sccache cargo build`."
            }
            Why::CheckoutVariable => {
                "Name the file on the command line, where cigen sees it, rather than handing it to a program through \
                 a variable, as in `node --require ./setup.js test.js`."
            }
            Why::Integer => "Assign it plainly, as in `N=3; echo \"$N\"`.",
            Why::ExpressionInSingleQuotes | Why::Expression => EXPRESSION,
            Why::Inline => {
                "Move the program into a script file the step names, as in `python3 ci/step.py`."
            }
            Why::DirectoryOption => "`cd` there first, as in `cd tools && make`.",
            Why::BackgroundWrite => {
                "Add `wait` before the write, so the background command can't run what the step writes, as in \
                 `make serve & wait; echo done > out.log`."
            }
            Why::WrapperOption => {
                "Write the wrapper's option with its value joined, or run the command without the wrapper: cigen \
                 must see which program runs, as in `timeout --signal=KILL 30 cargo test`."
            }
            Why::ShellText => {
                "Write the command without quotes, backslashes, globs or braces inside `-c`, or move it into a \
                 script file the step names, as in `sh -c 'cargo test'`."
            }
            Why::Eval
            | Why::Enable
            | Why::Exec
            | Why::Fc
            | Why::FindRuns
            | Why::FindDeletesUnconfined
            | Why::History
            | Why::Kill
            | Why::Let
            | Why::Mapfile
            | Why::Readarray
            | Why::Shopt
            | Why::XargsRuns
            | Why::BangAfterTime
            | Why::CaseFallsThrough
            | Why::Case
            | Why::CasePattern
            | Why::Select
            | Why::Trap
            | Why::Group
            | Why::MoveInLoop
            | Why::Command
            | Why::Substitution
            | Why::Coprocess
            | Why::Function
            | Why::FunctionBody
            | Why::OutOfPlace
            | Why::KeywordOutOfPlace
            | Why::Loop
            | Why::CompoundInPipe
            | Why::MoveInPipe
            | Why::PipeBesideMove
            | Why::RedirectionTarget
            | Why::Source
            | Why::StartupVariable
            | Why::SubshellInPipe
            | Why::If
            | Why::IfInPipe
            | Why::Alias
            | Why::ArithmeticBracket
            | Why::ArithmeticCommand
            | Why::Arithmetic
            | Why::ArithmeticUnseen => SCRIPT,
        }
    }
}
