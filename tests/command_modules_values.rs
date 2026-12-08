//! Values passed to a command with `- modules:` (#436), from #454's third review: a
//! `<< parameters.* >>` tag made of a value and the command's text around it is refused on
//! CircleCI, as one held in a value is, and a value that's wholly a key of the job's GitHub
//! `strategy.matrix` is checked against that key's values, as a cigen `matrix:` key's are.

mod support;

use support::fixture_repo::FixtureRepo;

fn config(provider: &str, command_run: &str, extra: &str, call: &str) -> String {
    format!(
        "provider: {provider}
commands:
  setup:
    parameters:
      s: {{ type: string, default: x }}
      t: {{ type: string, default: y }}
      soft: {{ type: boolean, default: false }}
    steps:
      - run: {command_run}
      - modules: all
      - run:
          command: make
          continue-on-error: << parameters.soft >>
workflows:
  ci:
    jobs:
      build:
        image: ubuntu-latest
        modules: [rust]
        inputs: ['src/**']
{extra}        steps:
          - {call}
"
    )
}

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
    (output.status.success(), said)
}

/// A `<` value next to `< parameters.secret >>` in the command's text, or two values that
/// make the tag between them.
#[test]
fn a_parameters_tag_made_across_a_value_is_refused() {
    for (command_run, call) in [
        (
            "\"echo MARK << parameters.s >>< parameters.t >>\"",
            "setup: { s: '<', t: 'y' }",
        ),
        (
            "\"echo MARK << parameters.s >><< parameters.t >>\"",
            "setup: { s: '<', t: '< parameters.secret >>' }",
        ),
    ] {
        let config = config("circleci", command_run, "", call);
        for command in ["validate", "generate"] {
            let (ok, said) = run(&config, command);
            assert!(!ok, "{call} {command}: {said}");
            assert!(
                said.contains("job `build` uses command `setup`: filled in, its step text")
                    && said.contains("which would read the job's own parameter"),
                "{call} {command}: {said}"
            );
        }
    }
    // The same text on GitHub, where `<<` isn't a template, is the shell's.
    let (ok, said) = run(
        &config(
            "github",
            "\"echo MARK << parameters.s >>< parameters.t >>\"",
            "",
            "setup: { s: '<', t: 'y' }",
        ),
        "validate",
    );
    assert!(ok, "{said}");
}

/// A value that's wholly a key of the job's GitHub `strategy.matrix`, including the values its
/// `include` entries give the key.
#[test]
fn a_github_matrix_value_is_checked_against_its_values() {
    let matrix = |values: &str| {
        format!(
            "        github:\n          strategy:\n            matrix:\n              soft: {values}\n              \
             include: [{{ soft: false }}]\n"
        )
    };
    let call = "setup: { soft: '${{ matrix.soft }}' }";
    let (ok, said) = run(
        &config("github", "echo hi", &matrix("[true]"), call),
        "validate",
    );
    assert!(ok, "{said}");
    let (ok, said) = run(
        &config("github", "echo hi", &matrix("[true, maybe]"), call),
        "validate",
    );
    assert!(!ok, "{said}");
    assert!(
        said.contains("parameter `soft` is of type boolean, and `maybe` isn't one"),
        "{said}"
    ); // A matrix cigen can't read gives no values: GitHub fills the value in as it runs.
    let expression =
        "        github:\n          strategy:\n            matrix: ${{ fromJSON(vars.MATRIX) }}\n";
    let (ok, said) = run(&config("github", "echo hi", expression, call), "validate");
    assert!(ok, "{said}");
}
