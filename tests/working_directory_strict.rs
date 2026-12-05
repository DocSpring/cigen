//! The layers that keep a skip from depending on how cigen tokenizes shell: the step's text is
//! normalized (continued lines joined, CircleCI's `\<<` read as `<<`), a raw-text check finds any
//! way it could change directory, and only then is it placed, if a small strict grammar reads
//! all of it. Each case was a false skip in an earlier version; each now runs.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::{
    always_runs_because, always_runs_warning, block_step, editing_the_script_reruns, fixture, step,
};

/// `step` with `command` in single quotes, so YAML keeps it as written.
fn quoted_step(command: &str) -> String {
    step(&format!("'{}'", command.replace('\'', "''")))
}

/// A here-doc appending to a file (`>>` after `<<EOF`) is a here-doc, not a CircleCI
/// parameter, and its apostrophe doesn't hide the `env -C` after it.
#[test]
fn a_here_doc_appending_to_a_file_doesnt_hide_a_move() {
    let command = "cat <<EOF >> \"$GITHUB_ENV\"\nNOTE=don't\nEOF\nenv -C tools sh check.sh";
    let warning = always_runs_warning(&fixture("", "", &block_step(command))).expect(command);
    assert!(
        warning.contains("`$GITHUB_ENV`") || warning.contains("directory option"),
        "{warning}"
    );
    // The `cd` after the body is followed: editing the script it reaches reruns the job.
    let command = "cat <<EOF >> notes.txt\ndon't\nEOF\ncd tools && sh check.sh";
    editing_the_script_reruns(&fixture("", "", &block_step(command)));
}

/// On CircleCI a here-doc is written `\<<EOF`; its body is still data, never script.
#[test]
fn a_circleci_here_doc_doesnt_hide_a_move() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          \
         - run:\n              name: Run tests\n              command: |\n                \
         cat \\<<EOF >> notes.txt\n                don't\n                EOF\n                \
         env -C tools sh check.sh\n",
    )
    .write("tools/check.sh", "echo checking\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .arg("generate")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("job `test` always runs") && stderr.contains("directory option"),
        "{stderr}"
    );
}

/// A continued line is joined before anything reads it: `cd\` then ` tools` is `cd tools`, and
/// is followed.
#[test]
fn a_continued_line_is_read_joined() {
    for command in [
        "cd\\\n  tools && sh check.sh",
        "c\\\nd tools && sh check.sh",
    ] {
        let repo = fixture("", "", &block_step(command));
        assert_eq!(always_runs_warning(&repo), None, "{command}");
        editing_the_script_reruns(&repo);
    }
}

/// A script read from standard input, or a command word that becomes `cd` only once expanded.
#[test]
fn a_move_built_at_run_time_always_runs() {
    for (command, why) in [
        (". /dev/stdin <<<'cd tools'; sh check.sh", "a here-string"),
        (
            "${CD:-cd} tools; sh check.sh",
            "a command word cigen can't read",
        ),
        ("$'\\x63d' tools; sh check.sh", "a `$'…'` or `$\"…\"` quote"),
        ("c''d tools; sh check.sh", "a command word cigen can't read"),
        ("{c,}d tools; sh check.sh", "a brace expansion"),
        ("$C$D tools; sh check.sh", "a command word cigen can't read"),
        (
            "$(printf '\\143d') tools; sh check.sh",
            "a command word cigen can't read",
        ),
        ("eval \"$(printf '\\143d tools')\"; sh check.sh", "`eval`"),
        ("command $GO tools; sh check.sh", "through `command`"),
        (
            "time $GO tools; sh check.sh",
            "a command word cigen can't read",
        ),
        ("! . ./tools/enter.sh; sh check.sh", "a sourced script"),
        ("{ . ./tools/enter.sh; }; sh check.sh", "a sourced script"),
    ] {
        always_runs_because(&fixture("", "", &quoted_step(command)), why);
    }
}

/// Under bash a piped command runs in a subshell, so its command word may expand. `shopt` (for
/// `lastpipe`) and a shell cigen doesn't read make the job always run.
#[test]
fn a_piped_command_word_expands_only_in_a_subshell() {
    let piped = "cd tools/sub; echo x | $GO cat; sh ../check.sh";
    let repo = fixture("", "", &quoted_step(piped));
    assert_eq!(always_runs_warning(&repo), None);
    editing_the_script_reruns(&repo);
    always_runs_because(
        &fixture("", "", &quoted_step(&format!("shopt -s lastpipe; {piped}"))),
        "`shopt`",
    );
    // zsh runs the last command of a pipeline in this shell; cigen doesn't read zsh at all (it
    // isn't on the test machine, so only the warning is checked).
    let zsh =
        "        github:\n          defaults:\n            run:\n              shell: zsh {0}\n";
    let warning = always_runs_warning(&fixture("", zsh, &quoted_step(piped))).expect("a warning");
    assert!(
        warning.contains("a `shell:` cigen doesn't read"),
        "{warning}"
    );
}

/// `CDPATH` changes where `cd a` lands, and `HOME` where `cd` and `~` go, however they're set.
#[test]
fn a_variable_cd_reads_always_runs() {
    for command in [
        "export CDPATH=tools; cd sub; sh ../check.sh",
        "declare -x CDPATH=tools; cd sub; sh ../check.sh",
        "read -r CDPATH < list; cd sub; sh ../check.sh",
        "HOME=$PWD/tools; cd; sh check.sh",
        "export HOME; cd; sh check.sh",
    ] {
        always_runs_because(
            &fixture("", "", &quoted_step(command)),
            "a variable `cd` reads",
        );
    }
}

/// A directory from a variable or a command's output can't be placed.
#[test]
fn a_cd_to_an_expansion_always_runs() {
    for (command, word) in [
        (r#"cd "$D" && sh check.sh"#, "`$D`"),
        ("cd $(dirname tools/check.sh) && sh check.sh", "`$(dirname"),
        ("pushd ${D} && sh check.sh", "`${D}`"),
    ] {
        always_runs_because(&fixture("", "", &quoted_step(command)), word);
    }
}
