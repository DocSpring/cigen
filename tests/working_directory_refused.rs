//! What the strict grammar refuses since #126's ninth review, each proven in mockci: a here-doc
//! of any kind (its body is text cigen won't read as shell or as data), a carriage return,
//! whitespace bash doesn't split on, `$[ ]` arithmetic, a path built from a variable, and
//! (round 10) a runner's script named by a variable or a template. A command parameter's default
//! is read like the step it fills.

mod support;

use std::time::{Duration, Instant};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};
use support::working_directory::{
    always_runs_because, always_runs_warning, block_step, editing_reruns, fixture, step,
};

/// The job always runs, and generate's warning holds `why`.
fn runs(steps: &str, why: &str) {
    let repo = fixture("", "", steps);
    always_runs_because(&repo, why);
}

#[test]
fn a_here_doc_always_runs() {
    for command in [
        "cat <<EOF\nhi\nEOF\nsh check.sh",
        "cat <<-'EOF'\n\thi\n\tEOF\nsh check.sh",
        // Wherever its body would end, the step is refused at the `<<`.
        "cat <<\"true x\"\nhi\ntrue x\nX=c\n${X}d tools\ntrue\nsh check.sh",
    ] {
        runs(&block_step(command), "a here-doc");
    }
}

#[test]
fn a_carriage_return_always_runs() {
    // Bash reads `cd tools\r` as a directory named `tools` and a carriage return.
    runs(&step("\"cd tools\\r\\nsh check.sh\""), "a carriage return");
}

#[test]
fn arithmetic_in_brackets_always_runs() {
    runs(
        &block_step("X=c\necho $[1 + 2]\n${X}d tools\nsh check.sh"),
        "an arithmetic `$[ ]`",
    );
}

/// A no-break space or a vertical tab is refused at once (it once sent the reader round
/// forever), and the job always runs.
#[test]
fn whitespace_bash_doesnt_split_on_is_refused_promptly() {
    for command in [
        "\"cd\u{a0}tools; sh check.sh\"",
        "\"cd tools\\vsh check.sh\"",
    ] {
        let repo = fixture("", "", "          - run: echo first\n");
        let config = repo.path().join(".cigen/config.yml");
        let text = std::fs::read_to_string(&config).unwrap();
        std::fs::write(
            &config,
            text.replace("          - run: echo first\n", &step(command)),
        )
        .unwrap();
        let started = Instant::now();
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["generate", "--config", ".cigen"])
            .timeout(Duration::from_secs(60))
            .output()
            .unwrap();
        // Refused under `strict_inputs`: generate fails, promptly.
        assert!(
            !output.status.success() && started.elapsed() < Duration::from_secs(60),
            "generate didn't finish on {command}: {output:?}"
        );
        always_runs_because(&repo, "whitespace other than spaces, tabs and newlines");
    }
}

#[test]
fn a_path_built_from_a_variable_always_runs() {
    for command in [
        "D=$X; sh ./$D/check.sh",
        "D=$X; sh \"$D\"/check.sh",
        "sh tools/$(echo check.sh)",
    ] {
        runs(&step(command), "a path built from a variable");
    }
}

/// A repository whose job calls the command `check`, with `parameter` (its default) and
/// `run` its step.
fn command_repo(parameter: &str, run: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n        steps:\n          - check\n",
    )
    .write(
        ".cigen/commands/check.yml",
        &format!(
            "parameters:\n  file: {{ type: string, default: {parameter} }}\nsteps:\n  \
             - name: Run tests\n    run: {run}\n"
        ),
    )
    .write("tools/check.sh", "echo checking\n")
    .write("tools/run.sh", "sh \"$1\"\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    repo
}

/// `sh tools/run.sh << parameters.file >>` hands the default's file to the script when a call
/// leaves it out, so an edit to that file reruns the job.
#[test]
fn a_command_parameters_default_is_read_like_its_step() {
    let repo = command_repo("tools/check.sh", "sh tools/run.sh << parameters.file >>");
    editing_reruns(&repo, "tools/check.sh");
}

/// The job always runs, and still runs after an edit to the script it runs.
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

/// Round 10, and the eleventh review's ruling: a command's parameter as a runner's script
/// (`sh << parameters.file >>`) is read with each value it can take (here its default), so the
/// job hashes that file and an edit to it reruns the job.
#[test]
fn a_parameter_as_a_runners_script_is_read_with_its_value() {
    editing_reruns(
        &command_repo("tools/check.sh", "sh << parameters.file >>"),
        "tools/check.sh",
    );
}

/// Round 10: an expansion as a runner's script, slash or not, always runs.
#[test]
fn a_variable_as_a_runners_script_always_runs() {
    for command in [
        "S=$X; sh $S",
        "S=$X; bash \"${S}\"",
        "S=$X; timeout 60 sh $S",
    ] {
        always_runs_and_follows_edits(
            &fixture("", "", &step(command)),
            "a value cigen can't see where it may name a script",
        );
    }
}

/// #802: a variable the step set to plain text earlier names that text, so the script it names
/// is hashed and an edit to it reruns the job.
#[test]
fn a_literal_set_earlier_names_its_script() {
    for command in [
        "S=tools/check.sh; sh $S",
        "D=tools; sh ./$D/check.sh",
        "S=tools/check.sh; bash \"${S}\"",
    ] {
        let repo = fixture("", "", &step(command));
        assert_eq!(always_runs_warning(&repo), None, "{command}");
        editing_reruns(&repo, "tools/check.sh");
    }
}
