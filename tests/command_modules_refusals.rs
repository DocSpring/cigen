//! What a command with `- modules:` (#436) refuses, found by #454's review: a call inlining
//! can't put in (the command is gone from `commands:`, so the generated config would call a
//! command it doesn't define), a value its parameter's type doesn't allow (no provider sees the
//! declaration once inlined), and on CircleCI a passed `<<`. Errors name the job, the command and
//! the step as written.

mod support;

use support::fixture_repo::FixtureRepo;

const COMMANDS: &str = "commands:
  setup:
    parameters:
      soft: { type: boolean, default: false }
      minutes: { type: integer, default: 5 }
      label: { type: string, default: build }
      level: { type: enum, enum: [one, two], default: one }
      var: { type: env_var_name, default: HOME }
    steps:
      - run: echo << parameters.label >> << parameters.level >> $<< parameters.var >>
      - modules: all
      - run:
          command: make
          continue-on-error: << parameters.soft >>
          timeout-minutes: << parameters.minutes >>
";

fn config(provider: &str, steps: &str) -> String {
    format!(
        "provider: {provider}
{COMMANDS}workflows:
  ci:
    jobs:
      build:
        image: ubuntu-latest
        modules: [rust]
        inputs: ['src/**']
        steps:
{steps}"
    )
}

/// What `command` says about the config, and whether it succeeded.
fn run(config: &str, command: &str) -> (bool, String) {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/lib.rs", "pub fn f() {}\n")
        .write("Cargo.toml", "[package]\nname = \"demo\"\n")
        .write("Cargo.lock", "# lock\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .arg(command)
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let generated = repo.path().join(".circleci/main.yml");
    let said = match std::fs::read_to_string(generated) {
        Ok(text) if command == "generate" => format!("{said}{text}"),
        _ => said,
    };
    (output.status.success(), said)
}

fn refused(config: &str, expected: &str) {
    for command in ["validate", "generate"] {
        let (ok, said) = run(config, command);
        assert!(!ok, "{command}: {said}");
        assert!(said.contains(expected), "{command}: {said}");
    }
}

/// A call nested in a CircleCI `when:`, or written with a value that isn't a mapping.
#[test]
fn a_call_inlining_cant_put_in_is_refused() {
    let nested = "          - when:\n              condition: true\n              steps:\n                - setup\n";
    for steps in [nested, "          - setup: oops\n"] {
        refused(
            &config("circleci", steps),
            "job `build` uses command `setup`, which has a `- modules:` step, in a form cigen can't \
             put into the job",
        );
    }
}

#[test]
fn a_value_its_type_doesnt_allow_is_refused() {
    for (given, expected) in [
        (
            "soft: maybe",
            "parameter `soft` is of type boolean, and `maybe` isn't one",
        ),
        (
            "minutes: abc",
            "parameter `minutes` is of type integer, and `abc` isn't one",
        ),
        (
            "label: 3",
            "parameter `label` is of type string, and `3` isn't one",
        ),
        (
            "level: three",
            "parameter `level` must be one of one, two, not `three`",
        ),
        (
            "var: 1BAD",
            "parameter `var` is of type env_var_name, and `1BAD` isn't one",
        ),
    ] {
        for provider in ["github", "circleci"] {
            refused(
                &config(provider, &format!("          - setup: {{ {given} }}\n")),
                &format!("job `build` uses command `setup`: {expected}"),
            );
        }
    }
    // The values each type does allow.
    let (ok, said) = run(
        &config(
            "circleci",
            "          - setup: { soft: true, minutes: 7, label: x, level: two, var: PATH_2 }\n",
        ),
        "generate",
    );
    assert!(ok, "{said}");
}

/// A module the job doesn't list, placed through the command: the error names the command and
/// the job's step that calls it.
#[test]
fn a_placement_error_names_the_command_and_the_step_as_written() {
    let config = config("github", "          - setup\n")
        .replace("      - modules: all\n", "      - modules: [node]\n");
    refused(
        &config,
        "job `build` places module `node` (through command `setup`), which it doesn't list",
    );
    let (_, said) = run(&config, "validate");
    assert!(said.contains("jobs.build.steps.0"), "{said}");
    assert!(
        said.contains("command `setup`'s `- modules:` step"),
        "{said}"
    );
}

/// On CircleCI, `\<<` is kept for the provider, so a here-doc can be written; a passed value
/// holding a bare `<<` is refused naming the parameter.
#[test]
fn circleci_keeps_the_escape_and_refuses_a_passed_template() {
    let heredoc = config("circleci", "          - setup\n").replace(
        "      - modules: all\n",
        "      - modules: all\n      - run: \"cat \\\\<<EOF\\nhi \\\\<< parameters.label >>\\nEOF\"\n",
    );
    // A here-doc is refused for skipping (`strict_inputs`); set aside, the text generates.
    let (ok, said) = run(&heredoc, "generate");
    assert!(!ok && said.contains(support::REFUSED), "{said}");
    let (ok, said) = run(&format!("strict_inputs: false\n{heredoc}"), "generate");
    assert!(ok, "{said}");
    assert!(said.contains("cat \\<<EOF"), "{said}");
    // An escaped template stays as written, as CircleCI reads it.
    assert!(said.contains("hi \\<< parameters.label >>"), "{said}");
    refused(
        &config(
            "circleci",
            "          - setup: { label: '<< parameters.y >>' }\n",
        ),
        "job `build` uses command `setup`: parameter `label`'s value `<< parameters.y >>` holds \
         `<< parameters.y >>`, which would read the job's own parameter",
    );
    refused(
        &config("circleci", "          - setup: { label: 'a << b' }\n"),
        "parameter `label`'s value `a << b` holds a `<<` CircleCI can't read as a tag",
    );
}

/// The job's hash, generated for CircleCI.
fn hash(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/lib.rs", "pub fn f() {}\n")
        .write("Cargo.toml", "[package]\nname = \"demo\"\n")
        .write("Cargo.lock", "# lock\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "build"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    stdout.lines().last().unwrap().to_string()
}

/// A CircleCI pipeline value is what a native command is passed too: it reaches the job as
/// written, and the job hashes as if the steps were written in it.
#[test]
fn a_pipeline_value_reaches_the_job_unchanged() {
    let through = config(
        "circleci",
        "          - setup: { label: '<< pipeline.git.branch >>' }\n",
    );
    let (ok, said) = run(&through, "generate");
    assert!(ok, "{said}");
    assert!(
        said.contains("echo << pipeline.git.branch >> one $HOME"),
        "{said}"
    );
    let inline = config(
        "circleci",
        "          - run: echo << pipeline.git.branch >> one $HOME\n          - modules: all\n          \
         - run:\n              command: make\n              continue-on-error: false\n              \
         timeout-minutes: 5\n",
    );
    assert_eq!(hash(&through), hash(&inline));
}

/// A value that's wholly one matrix key is checked against each of the key's values.
#[test]
fn a_matrix_value_is_checked_per_value() {
    let job = |values: &str| {
        config(
            "github",
            "          - setup: { soft: '${{ matrix.soft }}' }\n",
        )
        .replace(
            "        modules: [rust]\n",
            &format!("        modules: [rust]\n        matrix:\n          soft: {values}\n"),
        )
    };
    let (ok, said) = run(&job("[true, false]"), "validate");
    assert!(ok, "{said}");
    refused(
        &job("[true, maybe]"),
        "parameter `soft` is of type boolean, and `maybe` isn't one",
    );
}

/// The job's own `- modules:` step after a command that places the same module: both
/// placements are named, at the steps the job wrote.
#[test]
fn a_placement_twice_names_both_steps_as_written() {
    let config = config("github", "          - setup\n          - modules: all\n");
    let (ok, said) = run(&config, "validate");
    assert!(!ok, "{said}");
    assert!(
        said.contains(
            "job `build` places module `rust` twice: at step 0 (through command `setup`), and at step 1"
        ),
        "{said}"
    );
    assert!(said.contains("jobs.build.steps.1"), "{said}");
}
