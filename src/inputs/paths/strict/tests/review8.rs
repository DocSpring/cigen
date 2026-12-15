//! What the eighth review let the grammar read, measured against the module fixtures: literal
//! text in single quotes, POSIX escapes in double quotes, defaults that only read, plain matrix
//! values, and writes to `$GITHUB_ENV` and `$BASH_ENV` of harmless variables. Each comes with
//! the near miss that stays refused.

use super::{moves, refused};
use crate::inputs::paths::Rules;
use crate::inputs::paths::strict::{Move, strict_moves};

/// Reads `text` with no refusal: it moves only as `cd a` does.
fn read(text: &str) {
    assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
}

fn refused_because(text: &str, why: &str) {
    let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
    assert!(got.contains(why), "{text}: {got}");
}

#[test]
fn single_quotes_are_literal_under_bash_and_sh() {
    read("cd a; echo 'export PATH=\"$HOME/bin:$PATH\"' > out");
    // Text another program reads may expand a `$` the shell leaves alone (`sh -c 'sh $0'`),
    // so outside a command that runs nothing it's refused (#126's eleventh review).
    refused_because(
        "cd a; dpkg-query -W -f='${Version}\\n' curl",
        "a value cigen can't see",
    );
    read("cd a; echo 'a`b`'");
    // Under PowerShell and cmd they're still refused.
    let windows = strict_moves("echo 'a$b'", true, &Rules::default());
    assert!(
        matches!(windows.as_slice(), [Move::Unreadable(why)] if why.contains("in single quotes")),
        "{windows:?}"
    );
}

#[test]
fn a_backslash_in_double_quotes_is_read_as_bash_reads_it() {
    read("cd a; echo \"Dir::Cache \\\"$D/\\\"; x \\\\ \\$ \\`\"");
    // Before any other character it stands for itself (#350's `printf "…\t…\n"`).
    for text in [
        "cd a; echo \"x\\ny\"",
        "cd a; echo \"x\\'\"",
        "cd a; echo \"\\c\"",
        "cd a; printf \"https://archive.ubuntu.com/ubuntu/\\tpriority:1\\n\"",
    ] {
        read(text);
    }
    // A line continuation inside the quotes is still refused.
    refused_because("cd a; echo \"x\\\ny\"", "a backslash in double quotes");
    // The text a shell runs keeps the backslash, where it would be an escape: still refused.
    refused_because("cd a; sh -c \"cp\\ a b\"", "text a shell runs");
}

#[test]
fn a_default_that_only_reads_is_an_argument() {
    read("cd a; if [ \"${CIRCLE_BRANCH:-}\" = main ]; then echo x; fi");
    read("cd a; echo ${X-default} ${Y:-a/b.c}");
    for text in [
        "cd a; echo ${X:=y}",
        "cd a; echo ${X:?y}",
        "cd a; echo ${X:+y}",
        "cd a; echo ${X:-$Y}",
        "cd a; echo ${X:-a b}",
        "cd a; echo ${X:-a=b}",
        "cd a; echo ${X#y}",
    ] {
        refused_because(text, "a parameter expansion with an operator");
    }
    // Never a command word, nor a directory cigen places.
    refused_because("cd a; ${X:-cd} b", "a command word");
    assert!(
        moves("cd ${X:-a}")
            .iter()
            .any(|step| *step == Move::Cd("${X:-a}".into()))
    );
}

/// A matrix value cigen knows is put in before the grammar reads the step (`steps::matrix`), so
/// any `${{ matrix.<key> }}` left is a value it doesn't: refused (#126's eleventh review).
#[test]
fn a_matrix_expression_left_in_a_step_is_refused() {
    for text in [
        "echo ${{ matrix.other }}",
        "${{ matrix.target }} x",
        "echo ${{ matrix.target && 'x' }}",
    ] {
        refused_because(text, "an expression other than");
    }
}

#[test]
fn harmless_env_file_writes_are_read() {
    read("cd a; echo \"BUNDLE_PATH=$PWD/vendor/bundle\" >> \"$GITHUB_ENV\"");
    read("cd a; echo 'export KACHE_CACHE_DIR=\"$HOME/.cache/kache\"' >> \"$BASH_ENV\"");
    read("cd a; echo \"export BUNDLE_PATH=\\\"$PWD/vendor/bundle\\\"\" >> $BASH_ENV");
    read("cd a; echo X=1 >> ${GITHUB_ENV}");
    read("cd a; echo 'export PATH=\"$HOME/.cargo/bin:$PATH\"' >> \"$BASH_ENV\"");
}

/// #801: a fixed `unset` of plain names, sourced before later steps, runs nothing and names no
/// file. A guarded name, an option other than `-v`, an expansion, or the line in `$GITHUB_ENV`
/// (which takes only `NAME=value`) stays refused.
#[test]
fn a_fixed_unset_line_in_bash_env_is_read() {
    read("cd a; echo \"unset NODE_ENV APP_ENV DATABASE_URL\" >> \"${BASH_ENV}\"");
    read("cd a; echo 'unset -v NODE_ENV' >> \"$BASH_ENV\"");
    read("cd a; echo unset X >> $BASH_ENV");
    for text in [
        "echo 'unset PATH' >> \"$BASH_ENV\"",
        "echo 'unset X BASH_ENV' >> \"$BASH_ENV\"",
        "echo 'unset ENV' >> \"$BASH_ENV\"",
        "echo 'unset IFS' >> \"$BASH_ENV\"",
        "echo 'unset GLOBIGNORE' >> \"$BASH_ENV\"",
        "echo 'unset SHELLOPTS' >> \"$BASH_ENV\"",
        "echo 'unset BASHOPTS' >> \"$BASH_ENV\"",
        "echo 'unset PS4' >> \"$BASH_ENV\"",
        "echo 'unset LD_PRELOAD' >> \"$BASH_ENV\"",
        "echo 'unset LD_LIBRARY_PATH' >> \"$BASH_ENV\"",
        "echo 'unset HOME' >> \"$BASH_ENV\"",
        "echo 'unset RUSTC_WRAPPER' >> \"$BASH_ENV\"",
        "echo 'unset -f deploy' >> \"$BASH_ENV\"",
        "echo 'unset -n X' >> \"$BASH_ENV\"",
        "echo 'unset' >> \"$BASH_ENV\"",
        "echo 'unset $X' >> \"$BASH_ENV\"",
        "echo \"unset $X\" >> \"$BASH_ENV\"",
        "echo 'unset X; cd ..' >> \"$BASH_ENV\"",
        "echo 'unset X' >> \"$GITHUB_ENV\"",
    ] {
        refused_because(text, "`$GITHUB_PATH` or `$BASH_ENV`");
    }
    // Any text naming `CDPATH` is refused before the env file is read.
    refused_because(
        "echo 'unset CDPATH' >> \"$BASH_ENV\"",
        "a variable `cd` reads",
    );
}

#[test]
fn any_other_env_file_write_is_refused() {
    for text in [
        // A value that expands to anything but a runner directory.
        "echo \"X=$OTHER\" >> \"$GITHUB_ENV\"",
        "echo \"X=$(cat f)\" >> \"$GITHUB_ENV\"",
        "echo 'export PATH=\"$GITHUB_WORKSPACE/bin:$PATH\"' >> \"$BASH_ENV\"",
        // A variable that changes how later scripts run or where they go.
        "echo 'export PROMPT_COMMAND=x' >> \"$BASH_ENV\"",
        "echo 'export SHELLOPTS=x' >> \"$BASH_ENV\"",
        "echo 'export ENV=x' >> \"$BASH_ENV\"",
        // Quotes and `export` mean something only where the file is sourced.
        "echo 'export X=1' >> \"$GITHUB_ENV\"",
        // Not `echo LINE`.
        "printf 'X=1\\n' >> \"$GITHUB_ENV\"",
        "echo -e 'X=1\\nY=2' >> \"$GITHUB_ENV\"",
        "echo >> \"$GITHUB_ENV\"",
        "cat vars >> \"$GITHUB_ENV\"",
        "echo X=1 | tee -a \"$GITHUB_ENV\"",
        "bash -c 'echo X=1 >> $GITHUB_ENV'",
        "cat \"$BASH_ENV\"",
        // A group or loop whose output goes to the file.
        "{ echo X=1; } >> \"$GITHUB_ENV\"",
        "for x in a; do echo X=$x; done >> \"$GITHUB_ENV\"",
        // The file named another way.
        "F=$GITHUB_ENV; echo X=1 >> \"$F\"",
        "echo X=1 >> \"$GITHUB_ENV.bak\"",
    ] {
        refused_because(text, "`$GITHUB_PATH` or `$BASH_ENV`");
    }
    // A word that sets one is refused wherever it is.
    refused_because(
        "echo PROMPT_COMMAND=x >> \"$GITHUB_ENV\"",
        "a startup file variable",
    );
}
