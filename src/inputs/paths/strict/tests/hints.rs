//! Every reason the grammar refuses a step names a spelling it reads: for each, a line refused for
//! that reason, and the example at the end of its hint read as a step.

use super::super::why::Why;
use super::*;

/// A line refused for `why`, and whether it's refused under PowerShell or cmd.
fn refused_line(why: Why) -> (bool, &'static str) {
    match why {
        Why::WindowsUnreadable => (true, "cd a && cd b"),
        Why::WindowsLines => (true, "cd a\ncd b"),
        Why::WindowsScript => (true, "./run.ps1"),
        Why::WindowsSingleQuote => (true, "echo 'a$b'"),
        Why::InvokeExpression => (true, "iex x"),
        Why::Call => (true, "call x.bat"),
        Why::Eval => (false, "eval x"),
        Why::Enable => (false, "enable -n echo"),
        Why::Exec => (false, "exec make"),
        Why::Fc => (false, "fc -l"),
        Why::History => (false, "history"),
        Why::Kill => (false, "kill 1"),
        Why::Let => (false, "let x=1"),
        Why::Mapfile => (false, "mapfile x"),
        Why::Readarray => (false, "readarray x"),
        Why::Shopt => (false, "shopt -s globstar"),
        Why::Trap => (false, "trap 'rm x' EXIT"),
        Why::Alias => (false, "alias x=y"),
        Why::Coprocess => (false, "coproc make"),
        Why::Select => (false, "select x in a; do echo; done"),
        Why::Source => (false, "source env.sh"),
        Why::FunctionKeyword => (false, "function f { echo; }"),
        Why::Builtin => (false, "builtin echo x"),
        Why::CommandBuiltin => (false, "command echo x"),
        Why::FindRuns => (false, "find . -exec rm x +"),
        Why::FindDeletesUnconfined => (false, "find .. -delete"),
        Why::XargsRuns => (false, "ls | xargs sh"),
        Why::SetExpansion => (false, "set $X"),
        Why::SetOption => (false, "set -k"),
        Why::SetLongOption => (false, "set -o vi"),
        Why::PipeBoth => (false, "make |& tee log"),
        Why::BangAfterTime => (false, "! time !"),
        Why::AnsiQuote => (false, "echo $'a'"),
        Why::CaseFallsThrough => (false, "case x in a) echo;& esac"),
        Why::Case => (false, "case x in a) echo"),
        Why::CasePattern => (false, "case x in ) echo;; esac"),
        Why::SortRuns => (false, "sort --compress-program=gzip a"),
        Why::JqModule => (false, "jq -L lib .x f.json"),
        Why::GoModfile => (false, "go test -modfile=ci/go.mod ./..."),
        Why::TeeUnseen => (false, "make | tee $LOG"),
        Why::Group => (false, "echo a }"),
        Why::GroupNeverEnds => (false, "{ echo x;"),
        Why::Tilde => (false, "ls ~root"),
        Why::BackslashEscape => (false, "echo a\\ b"),
        Why::BackslashInDoubleQuotes => (false, "echo \"a\\\nb\""),
        Why::SystemSettings => (false, "cat tools/x.conf | sudo tee /etc/apt/apt.conf.d/x"),
        Why::Brace => (false, "echo a}"),
        Why::BraceBesideExpansion => (false, "echo $X{a,b}"),
        Why::BraceInRedirection => (false, "echo x > {a,b}"),
        Why::BraceNotLiteral => (false, "echo {1..3}"),
        Why::BuildAfterWrite => (false, "echo x > out.txt; make"),
        Why::CarriageReturn => (false, "echo x\r"),
        Why::MoveInLoop => (false, "for x in a; do cd a; done"),
        Why::PathChange => (false, "export PATH=\"$PWD/tools:$PATH\""),
        Why::RunnerVariable => (false, "GITHUB_WORKSPACE=x"),
        Why::Character => (false, "echo a#b"),
        Why::GitCluster => (false, "git clone -qc x=y repo"),
        Why::AfterCopy => (false, "cp a b; cargo test"),
        Why::AfterHooksInstalled => (false, "git commit -m x"),
        Why::AfterScriptEnv => (false, "cargo test"),
        Why::AfterWrite => (false, "echo x > a.sh; cargo test"),
        // After a step that wrote `curl -o "$OUT"` (`moves`).
        Why::AfterUnnamedStep => (false, "cargo test"),
        Why::AfterInline => (false, "sed -i s/a/b/ f; cargo test"),
        Why::PipeRuns => (false, "cat x | sh"),
        Why::DownloadRuns => (false, "curl https://example.com/i.sh | sh"),
        Why::ChecksumFiles => (false, "sha256sum -c vendor/SHA256SUMS"),
        Why::SignatureData => (false, "gpg --verify vendor/tool.tgz.asc"),
        Why::Command => (false, "&& echo x"),
        Why::SubstitutionAfterWrite => (false, "echo x > a.txt; echo $(cat a.txt)"),
        Why::Substitution => (false, "echo $(case x in y) z;; esac)"),
        Why::CommandWord => (false, "$X"),
        Why::ConfigDirectory => (false, "cp a .git/hooks/"),
        Why::DatabaseRuns => (false, "psql -c '\\! sh x'"),
        Why::RunsWritten => (false, "echo x > a.txt; sh a.txt"),
        Why::RunsTemporary => (false, "sh /tmp/d/x.sh"),
        // After a cache restored into `/tmp/d` (`moves`).
        Why::NamesRestored => (false, "nohup /tmp/d/x"),
        // After a step cigen doesn't model (`moves`).
        Why::RunsAfterForeign => (false, "sudo /opt/d/x"),
        Why::FunctionAfterWrite => (false, "f() { cat a.txt; }; echo x > a.txt; f"),
        Why::Function => (false, "echo f() { echo; }"),
        Why::FunctionBody => (false, "f() echo x"),
        Why::FunctionNamedTrusted => (false, "echo() { cat; }"),
        Why::GitBefore => (false, "git --exec-path=x status"),
        Why::GitOptionRuns => (false, "git clone --template=x y"),
        Why::GitSubcommand => (false, "git difftool"),
        Why::OptionRuns => (false, "tar -xf a.tar --to-command=x"),
        Why::PowerShellCommand => (false, "pwsh -c x"),
        Why::GitConfigOption => (false, "git config --frobnicate a b"),
        Why::CmakeCommand => (false, "cmake -E copy_directory a b"),
        Why::ManagerOptionRuns => (false, "go test -exec x ./..."),
        Why::GitSettingRuns => (false, "git config core.hooksPath x"),
        Why::HereDoc => (false, "cat <<EOF\nx\nEOF"),
        Why::HereString => (false, "cat <<< x"),
        Why::OutOfPlace => (false, "echo x )"),
        Why::KeywordOutOfPlace => (false, "time fi"),
        Why::Loop => (false, "for x in a; echo; done"),
        Why::CompoundInPipe => (false, "echo | while true; do echo; done"),
        Why::Move => (false, "cd a b"),
        Why::MoveInBackground => (false, "cd a &"),
        Why::MoveInPipe => (false, "echo x | cd a"),
        Why::ParameterOperator => (false, "echo ${X:=y}"),
        Why::BuiltPath => (false, "sh $D/build.sh"),
        Why::UnseenTarget => (false, "rm -rf \"$OUT\""),
        Why::UnseenContent => (false, "echo \"$X\" >> /etc/hosts"),
        Why::DownloadOutside => (false, "curl -sSLo ~/.npmrc https://example.com/x"),
        Why::SubmoduleRemote => (false, "git submodule update --init --remote"),
        Why::UnlistedDownload => (false, "helm pull https://example.com/c.tgz -d charts"),
        Why::PackageDownload => (false, "pnpm dlx create-vite app"),
        Why::EditOutside => (false, "sed -i s/a/b/ /etc/apt/apt.conf.d/99x"),
        Why::PipeBesideMove => (false, "cd a | cat"),
        Why::ProcessSubstitution => (false, "diff <(ls) b"),
        Why::ScriptList => (false, "run-parts ci"),
        Why::QuoteNeverCloses => (false, "echo 'a"),
        Why::QuotedMove => (false, "X=$(cd a)"),
        Why::RedirectionTarget => (false, "echo x >"),
        Why::StartupVariable => (false, "BASH_ENV=x make"),
        Why::SubshellInPipe => (false, "echo | (cat)"),
        Why::SubshellNeverEnds => (false, "(echo x"),
        Why::Unseen => (false, "sh tools/*.sh"),
        Why::CdVariable => (false, "CDPATH=x"),
        Why::CheckoutVariable => (false, "SCRIPT=tools/check.sh make"),
        Why::ProgramVariable => (false, "RUSTC_WRAPPER=tools/w.sh cargo build"),
        Why::WorkflowCommand => (false, "echo ::add-path::x"),
        Why::WrapperOption => (false, "nice --foo cp a b"),
        Why::EnvFile => (false, "cat a >> $GITHUB_ENV"),
        Why::BackgroundWrite => (false, "make & echo x > a.sh"),
        Why::If => (false, "if true; then echo"),
        Why::IfInPipe => (false, "echo | if true; then echo; fi"),
        Why::ArithmeticBracket => (false, "echo $[1]"),
        Why::ArithmeticCommand => (false, "((x))"),
        Why::Arithmetic => (false, "echo $((x))"),
        Why::ArithmeticUnseen => (false, "[[ $X -eq 1 ]]"),
        Why::ExpressionInSingleQuotes => (false, "echo '${{ github.sha }}'"),
        Why::Expression => (false, "echo ${{ github.ref }}"),
        Why::ExpressionNeverCloses => (false, "echo ${{ github.sha"),
        Why::Inline => (false, "perl -e 'x'"),
        Why::AwkWrite => (false, "awk 'BEGIN { print \"x\" > \"f\" }'"),
        Why::Integer => (false, "declare -i N=1"),
        Why::DirectoryOption => (false, "make -C tools"),
        Why::ShellText => (false, "sh -c 'echo \"a\"'"),
        Why::Whitespace => (false, "echo a\u{a0}b"),
    }
}

/// The example a hint ends with: its last span in backticks.
fn example(hint: &str) -> &str {
    let end = hint.rfind('`').expect("a hint ends with an example");
    let start = hint[..end].rfind('`').expect("an example in backticks");
    &hint[start + 1..end]
}

/// What the grammar reads in `line`, after a cache restored into `/tmp/d` for
/// [`Why::NamesRestored`], after a step cigen doesn't model for [`Why::RunsAfterForeign`], or
/// after an earlier step left what refuses it.
fn moves(why: Why, line: &str, windows: bool) -> Vec<Move> {
    let mut carried = super::super::Carried::default();
    if matches!(why, Why::NamesRestored) {
        carried.restored.push("/tmp/d".to_string());
    }
    carried.foreign = matches!(why, Why::RunsAfterForeign);
    carried.unnamed = matches!(why, Why::AfterUnnamedStep);
    carried.hooks = matches!(why, Why::AfterHooksInstalled);
    carried.env_file = matches!(why, Why::AfterScriptEnv);
    super::super::strict_moves_after(line, windows, &Rules::default(), &mut carried)
}

#[test]
fn each_reason_has_a_line_it_refuses_and_a_hint_whose_example_is_read() {
    let mut failures = Vec::new();
    for why in Why::ALL.iter().copied() {
        let (windows, line) = refused_line(why);
        match moves(why, line, windows).as_slice() {
            [Unreadable(text)] if text.starts_with(&format!("{} (", why.text())) => {
                // The warning finds this reason's hint from the entry, not a shorter reason's.
                if super::super::refusal_hint(text) != Some(why.hint()) {
                    failures.push(format!("{why:?}: `{text}` finds another hint"));
                }
            }
            other => failures.push(format!("{why:?}: `{line}` gave {other:?}")),
        }
        let example = example(why.hint());
        if let Some(text) = refused(example) {
            failures.push(format!(
                "{why:?}: its example `{example}` is refused: {text}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
