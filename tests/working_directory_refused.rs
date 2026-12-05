//! What the strict grammar refuses since #126's ninth review, each proven in mockci: a here-doc
//! of any kind (its body is text cigen won't read as shell or as data), a carriage return,
//! whitespace bash doesn't split on, `$[ ]` arithmetic, and a path built from a variable. A
//! command parameter's default is read like the step it fills.

mod support;

use std::time::{Duration, Instant};
use support::fixture_repo::FixtureRepo;
use support::working_directory::{
    always_runs_because, block_step, editing_the_script_reruns, fixture, step,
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
        assert!(
            output.status.success() && started.elapsed() < Duration::from_secs(60),
            "generate didn't finish on {command}: {output:?}"
        );
        always_runs_because(&repo, "whitespace other than spaces, tabs and newlines");
    }
}

#[test]
fn a_path_built_from_a_variable_always_runs() {
    for command in [
        "D=tools; sh ./$D/check.sh",
        "D=tools; sh \"$D\"/check.sh",
        "sh tools/$(echo check.sh)",
    ] {
        runs(&step(command), "a path built from a variable");
    }
}

/// `sh << parameters.script >>` runs the default's script when a call leaves it out, so an
/// edit to that script reruns the job.
#[test]
fn a_command_parameters_default_is_read_like_its_step() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n        steps:\n          - check\n",
    )
    .write(
        ".cigen/commands/check.yml",
        "parameters:\n  script: { type: string, default: tools/check.sh }\nsteps:\n  \
         - name: Run tests\n    run: sh << parameters.script >>\n",
    )
    .write("tools/check.sh", "echo checking\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    editing_the_script_reruns(&repo);
}
