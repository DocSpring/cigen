//! #855: a command called inside a CircleCI `when:` or `unless:` is read where it runs, like any
//! other call. A command there called before a pull by a reference cigen can't see (#806) isn't
//! taken to run after it, and one called after it is still refused.

mod support;

use support::fixture_repo::FixtureRepo;

/// `check_paths` loops over paths: not harmless after an unseen pull. `restore_build` calls it
/// inside a `when:`, and `restore_all` calls `restore_build` inside an `unless:`. `steps` are the
/// job's steps.
fn config(steps: &str) -> String {
    format!(
        "provider: circleci
commands:
  check_paths:
    parameters:
      paths: {{ type: string }}
    steps:
      - run:
          name: Check Paths
          command: |
            for p in << parameters.paths >>; do
              [ -e \"$p\" ] || exit 1
            done
  restore_build:
    parameters:
      strict: {{ type: boolean, default: true }}
    steps:
      - when:
          condition: << parameters.strict >>
          steps:
            - check_paths: {{ paths: build }}
  restore_all:
    parameters:
      quick: {{ type: boolean, default: false }}
    steps:
      - unless:
          condition: << parameters.quick >>
          steps:
            - restore_build
workflows:
  ci:
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
{steps}"
    )
}

const RESTORE: &str = "          - restore_build\n";
const RESTORE_ALL: &str = "          - restore_all\n";
const CHECK: &str = "          - check_paths: { paths: build }\n";
const PULL: &str =
    "          - run: { name: Pull Base, command: 'docker pull \"example/base:${BASE_TAG}\"' }\n";

/// `cigen validate`: whether it passed, and what it printed.
fn validate(config: &str) -> (bool, String) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .arg("validate")
        .output()
        .unwrap();
    let printed = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    (output.status.success(), printed)
}

#[test]
fn a_command_inside_when_before_an_unseen_pull_is_read_before_it() {
    let (passed, printed) = validate(&config(&format!("{RESTORE}{PULL}")));
    assert!(passed, "{printed}");
    let (passed, printed) =
        validate(&config(&format!("{RESTORE}{PULL}")).replace("- when:", "- unless:"));
    assert!(passed, "{printed}");
}

#[test]
fn a_command_inside_when_after_an_unseen_pull_is_still_refused() {
    let (passed, printed) = validate(&config(&format!("{PULL}{RESTORE}")));
    assert!(!passed, "{printed}");
    assert!(
        printed.contains("an image pulled by a reference cigen can't see, then `[ -e $p ]`"),
        "{printed}"
    );
}

/// Two levels: `restore_all` calls `restore_build` inside an `unless:`, which calls `check_paths`
/// inside a `when:`. Before the pull it's valid; after it, refused.
#[test]
fn a_command_two_levels_inside_branches_is_read_where_it_runs() {
    let (passed, printed) = validate(&config(&format!("{RESTORE_ALL}{PULL}")));
    assert!(passed, "{printed}");
    let (passed, printed) = validate(&config(&format!("{PULL}{RESTORE_ALL}")));
    assert!(!passed, "{printed}");
    assert!(printed.contains("then `[ -e $p ]`"), "{printed}");
}

/// An `unless:` is read like a `when:`: after the pull, its command is refused.
#[test]
fn a_command_inside_unless_after_an_unseen_pull_is_still_refused() {
    let config = config(&format!("{PULL}{RESTORE}")).replace("- when:", "- unless:");
    let (passed, printed) = validate(&config);
    assert!(!passed, "{printed}");
    assert!(printed.contains("then `[ -e $p ]`"), "{printed}");
}

/// A command called both inside a `when:` and as a plain step is read at each call: either call
/// after the pull is refused, and both before it are valid.
#[test]
fn each_call_of_a_command_is_read_in_its_own_place() {
    for (steps, valid) in [
        (format!("{RESTORE}{CHECK}{PULL}"), true),
        (format!("{RESTORE}{PULL}{CHECK}"), false),
        (format!("{CHECK}{PULL}{RESTORE}"), false),
    ] {
        let (passed, printed) = validate(&config(&steps));
        assert_eq!(passed, valid, "{steps}: {printed}");
        if !valid {
            assert!(printed.contains("then `[ -e $p ]`"), "{steps}: {printed}");
        }
    }
}

/// An `unless:` inside a `when:` in one command, and the job's own `when:` calling the command:
/// each read where it runs, valid before the pull and refused after it.
#[test]
fn nested_branches_and_the_jobs_own_when_are_read_where_they_run() {
    let nested = config("").replace(
        "            - check_paths: { paths: build }\n  restore_all:",
        "            - unless:\n                condition: << parameters.strict >>\n                \
         steps:\n                  - check_paths: { paths: build }\n  restore_all:",
    );
    let jobs_when = "          - when:\n              condition: true\n              steps:\n                \
                     - check_paths: { paths: build }\n";
    for (before, after) in [
        (
            format!("{nested}{RESTORE}{PULL}"),
            format!("{nested}{PULL}{RESTORE}"),
        ),
        (
            config(&format!("{jobs_when}{PULL}")),
            config(&format!("{PULL}{jobs_when}")),
        ),
    ] {
        let (passed, printed) = validate(&before);
        assert!(passed, "{before}\n{printed}");
        let (passed, printed) = validate(&after);
        assert!(!passed, "{after}\n{printed}");
        assert!(printed.contains("then `[ -e $p ]`"), "{printed}");
    }
}
