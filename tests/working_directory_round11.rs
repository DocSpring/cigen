//! The eleventh review of #126, each case proven in mockci. A value cigen can't see stands only
//! where it can't name a script that runs, whatever runs the script. An expression
//! in single quotes counts. So does a `..` after a symbolic link, a template in a CircleCI
//! `working_directory`, and `~+` or `~name`. Each job always runs, and still runs after an edit
//! to the script.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};
use support::working_directory::{
    always_runs_because, always_runs_warning, editing_reruns, fixture, job_hash, step,
};

/// The job is refused, or always runs, its error or warning holds `why`, and an edit to the
/// script runs it again.
fn always_runs_and_follows_edits(repo: &FixtureRepo, why: &str) {
    always_runs_because(repo, why);
    // Refused under `strict_inputs`, it has no workflow to run: generate failed, naming `why`.
    if !repo.path().join(WORKFLOW).exists() {
        return;
    }
    repo.write("tools/check.sh", "echo checking harder\n");
    let changed = repo.commit("change the script");
    let run = simulator(repo).run(WORKFLOW, &push(&changed)).unwrap();
    assert!(run.job("test").ran("Run tests"), "{run}");
}

/// Finding 2 and its kin: a script named by a command's output, piped into a shell, or run
/// through text another program reads.
#[test]
fn a_value_cigen_cant_see_always_runs_whatever_runs_the_script() {
    for command in [
        "S=$(printf tools/%s.sh check); sh $S",
        "S=$X; cat $S | sh",
        "bash -c 'sh $0' tools/check.sh",
        "S=$X; awk -f $S /dev/null; nice -n 5 bash $S",
    ] {
        always_runs_and_follows_edits(
            &fixture("", "", &step(command)),
            "a value cigen can't see where it may name a script",
        );
    }
}

/// Finding 3: GitHub puts an expression's value in before the shell runs, quotes or not.
#[test]
fn an_expression_in_single_quotes_always_runs() {
    let steps = "          - name: Run tests\n            env: { S: tools/check.sh }\n            \
                 run: sh '${{ env.S }}'\n";
    always_runs_and_follows_edits(&fixture("", "", steps), "an expression in single quotes");
}

/// Finding 7: `scripts/l` is a link to `../tools/sub`, so `..` from it is `tools`, not
/// `scripts`: `sh ../check.sh` runs `tools/check.sh`. The hash step finds the link, so the job
/// can't skip.
#[cfg(unix)]
#[test]
fn a_dot_dot_after_a_symbolic_link_always_runs() {
    for (working_directory, command) in [
        ("scripts/l", "sh ../check.sh"),
        (".", "sh scripts/l/../check.sh"),
    ] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
                 image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
                 - name: Run tests\n            run: {command}\n            \
                 working-directory: {working_directory}\n"
            ),
        )
        .write("tools/check.sh", "echo checking\n")
        .write("tools/sub/README.md", "below tools\n")
        .write("scripts/check.sh", "echo the other one\n")
        .write("src/lib.rs", "pub fn one() {}\n");
        // Generated before the link exists, so only the hash step sees it: it can't hash the
        // job, so the job runs on every push, the same commit again included. (With the link
        // there, `generate` refuses the step, `strict_inputs`.)
        repo.generate();
        std::os::unix::fs::symlink("../tools/sub", repo.path().join("scripts/l")).unwrap();
        let refused = repo.try_generate().unwrap_err();
        assert!(
            refused.contains("a `..` after a symbolic link"),
            "{refused}"
        );
        let mut sim = simulator(&repo);
        let first = repo.commit("initial");
        for _ in 0..2 {
            let run = sim.run(WORKFLOW, &push(&first)).unwrap();
            assert!(
                run.job("test").ran("Run tests"),
                "{working_directory}: {run}"
            );
        }
        repo.write("tools/check.sh", "echo checking harder\n");
        let changed = repo.commit("change the script");
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(run.job("test").ran("Run tests"), "{run}");
    }
}

/// Finding 8: a CircleCI template in a run step's `working_directory` is a directory cigen
/// can't place.
#[test]
fn a_template_in_a_circleci_working_directory_always_runs() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          \
         - run:\n              name: Run tests\n              command: sh check.sh\n              \
         working_directory: << pipeline.parameters.d >>\n",
    )
    .write("tools/check.sh", "echo checking\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate_unless_refused();
    let warning = always_runs_warning(&repo).expect("the job always runs");
    assert!(warning.contains("pipeline.parameters.d"), "{warning}");
}

/// Finding 9: `~+` is the current directory and `~name` a user's home, neither placed.
#[test]
fn a_tilde_other_than_home_always_runs() {
    for command in ["sh ~+/tools/check.sh", "sh ~runner/work/x/tools/check.sh"] {
        always_runs_and_follows_edits(&fixture("", "", &step(command)), "a `~` other than `~/`");
    }
}

/// A plain matrix value cigen knows is put in, once per value, so the hash follows the script
/// any value names; a value it doesn't know (a key only `include` sets) always runs.
#[test]
fn a_matrix_value_is_read_once_per_value() {
    let config = |matrix: &str| {
        format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
             image: rust:latest\n        inputs: ['src/**']\n        github:\n          \
             strategy:\n            matrix:\n              {matrix}\n        steps:\n          \
             - name: Run tests\n            run: sh tools/${{{{ matrix.script }}}}.sh\n"
        )
    };
    let known = config("script: [check, other]");
    let hash = |check: &str, other: &str| {
        job_hash(&[
            ("cigen.yml", &known),
            ("tools/check.sh", check),
            ("tools/other.sh", other),
            ("src/lib.rs", "pub fn one() {}\n"),
        ])
    };
    let first = hash("echo a\n", "echo b\n");
    assert_eq!(first, hash("echo a\n", "echo b\n"), "the job hashes");
    assert_ne!(first, hash("echo changed\n", "echo b\n"), "tools/check.sh");
    assert_ne!(first, hash("echo a\n", "echo changed\n"), "tools/other.sh");

    // A key only `include:` sets is read with each entry's value (#606).
    let repo = fixture(
        "",
        "        github:\n          strategy:\n            matrix:\n              \
         include: [{ script: check }]\n",
        &step("sh tools/${{ matrix.script }}.sh"),
    );
    assert_eq!(always_runs_warning(&repo), None);
    // One whose value isn't a plain word isn't.
    let repo = fixture(
        "",
        "        github:\n          strategy:\n            matrix:\n              \
         include: [{ script: check }, { script: '$(x)' }]\n",
        &step("sh tools/${{ matrix.script }}.sh"),
    );
    let warning = always_runs_warning(&repo).expect("the job always runs");
    assert!(warning.contains("an expression other than"), "{warning}");
}

/// A CircleCI template whose value cigen doesn't know, as a script, always runs; the warning
/// shows it as the step wrote it, with what to change.
#[test]
fn a_template_cigen_doesnt_know_always_runs_and_is_shown_as_written() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          \
         - run:\n              name: Run tests\n              \
         command: echo checking && sh << pipeline.parameters.script >>\n",
    )
    .write("tools/check.sh", "echo checking\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate_unless_refused();
    let warning = always_runs_warning(&repo).expect("the job always runs");
    for part in [
        "a value cigen can't see where it may name a script",
        "sh << pipeline.parameters.script >>",
        "a template or a glob may stand only in",
    ] {
        assert!(warning.contains(part), "{part}: {warning}");
    }
}

/// A cigen command's parameter is read with each value a call gives it, as well as its default,
/// so an edit to the script a call names reruns the job.
#[test]
fn a_parameter_is_read_with_each_calls_value() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
         - check: { file: tools/other.sh }\n",
    )
    .write(
        ".cigen/commands/check.yml",
        "parameters:\n  file: { type: string, default: tools/check.sh }\nsteps:\n  \
         - name: Run tests\n    run: sh << parameters.file >>\n",
    )
    .write("tools/check.sh", "echo checking\n")
    .write("tools/other.sh", "echo other\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    editing_reruns(&repo, "tools/other.sh");
}

/// `rm`, `mkdir` and `touch` run no program, so a value may stand among their arguments; a later
/// command that runs a script is still judged on its own: hashed when it names it literally,
/// refused when a value cigen can't see names it.
#[test]
fn a_command_after_rm_or_touch_is_judged_on_its_own() {
    let repo = fixture(
        "",
        "",
        &step("rm -f \"$RUNNER_TEMP/old.sh\" && mkdir -p \"$RUNNER_TEMP/d\" && sh tools/check.sh"),
    );
    editing_reruns(&repo, "tools/check.sh");

    let refused = fixture(
        "",
        "",
        &step("touch \"$RUNNER_TEMP/s.sh\" && sh \"$RUNNER_TEMP/s.sh\" tools/check.sh"),
    );
    // The script `sh` runs is a path built from a variable, refused before the wider rule.
    always_runs_and_follows_edits(&refused, "a path built from a variable");
}

/// Round 11b, w24 and w26: a pipe carries a script's name to a command that runs it, so the job
/// always runs and still runs after an edit to the script; `curl … | sh` likewise.
#[test]
fn a_script_named_through_a_pipe_always_runs() {
    // `xargs` has its own reason since the twelfth review (`working_directory_round12`).
    for (command, why) in [
        ("S=tools/check.sh; echo $S | xargs sh", "`xargs` running"),
        ("printf tools/%s.sh check | xargs -n1 sh", "`xargs` running"),
        (
            "cat tools/list | sh",
            "a command after a pipe that may run what it reads",
        ),
        // A download has its own reason since #926.
        (
            "curl -sSf https://example.invalid/install.sh | sh",
            "a download piped into a command that may run it",
        ),
    ] {
        always_runs_and_follows_edits(&fixture("", "", &step(command)), why);
    }
}

/// A pipe through filters that run nothing they read still lets the job skip, and an edit to the
/// script the step names reruns it.
#[test]
fn a_filter_only_pipe_still_skips() {
    let repo = fixture(
        "",
        "",
        &step("sh tools/check.sh | grep checking | sort | wc -l"),
    );
    editing_reruns(&repo, "tools/check.sh");
}
