//! A command's parameter is cigen's own syntax: `<< parameters.x >>` is put in before any shell
//! runs, so at each call cigen knows the step's whole text (#350). A literal argument, of any
//! number of words or none, is read as the text it makes; only a value that comes from the run
//! (another template, a GitHub expression where a script may stand) is one cigen can't see.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};
use support::working_directory::{always_runs_warning, editing_reruns};

/// A repository whose job `test` has `calls` (YAML list items) of the command `deps`, whose
/// parameter `extra` defaults to nothing and whose step runs `run`.
fn repo(calls: &str, run: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
             image: rust:latest\n        inputs: ['src/**']\n        steps:\n{calls}"
        ),
    )
    .write(
        ".cigen/commands/deps.yml",
        &format!(
            "parameters:\n  extra: {{ type: string, default: '' }}\nsteps:\n  \
             - name: Run tests\n    run: {run}\n"
        ),
    )
    .write("tools/check.sh", "echo checking\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate_unless_refused();
    repo
}

const CALLS: &str = "          - deps\n          - deps: { extra: ffmpeg }\n          \
                     - deps: { extra: ffmpeg libpam-dev }\n";

/// The case from #350: a package list with an optional tail, given as nothing, one word and
/// two.
#[test]
fn literal_arguments_of_any_length_let_the_job_skip() {
    let run = "apt-get install --no-install-recommends -y libidn11-dev << parameters.extra >>";
    let repo = repo(CALLS, run);
    assert_eq!(always_runs_warning(&repo), None);
    let mut sim = simulator(&repo);
    sim.provide_command("apt-get", "echo \"apt-get $*\"\n")
        .unwrap();
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    // Another argument is another step: the job runs.
    let changed = CALLS.replace("libpam-dev", "libpq-dev");
    let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
    repo.write(".cigen/config.yml", &config.replace(CALLS, &changed));
    repo.generate();
    let second = repo.commit("another package");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&second)).unwrap()));
}

/// A literal argument of several words that names a script: the script is hashed.
#[test]
fn a_script_in_a_literal_argument_is_hashed() {
    let calls = "          - deps: { extra: tools/check.sh --strict }\n";
    let repo = repo(calls, "sh << parameters.extra >>");
    assert_eq!(always_runs_warning(&repo), None);
    editing_reruns(&repo, "tools/check.sh");
}

/// A literal argument is read as shell, as it will run: one that hides what runs is refused
/// like the same text in a step.
#[test]
fn a_literal_argument_is_read_as_the_text_it_makes() {
    let calls = "          - deps: { extra: 'S=tools/check.sh; sh $S' }\n";
    let warning = always_runs_warning(&repo(calls, "<< parameters.extra >>"));
    assert!(warning.is_some_and(|w| w.contains("a value cigen can't see")));
}

/// An argument that comes from the run isn't a literal: where it may name a script, cigen
/// refuses the step.
#[test]
fn an_argument_from_the_run_always_runs() {
    for value in ["${{ github.event.inputs.script }}", "$SCRIPT"] {
        let calls = format!("          - deps: {{ extra: '{value}' }}\n");
        let warning = always_runs_warning(&repo(&calls, "sh << parameters.extra >>"));
        assert!(
            warning
                .as_deref()
                .is_some_and(|w| w.contains(support::REFUSED)),
            "{value}: {warning:?}"
        );
    }
}

/// The GitHub provider fills in `\\<< parameters.x >>` too (the escape is CircleCI's), so the
/// step runs the script the argument names: an edit to it must rerun the job.
#[test]
fn an_escaped_template_still_follows_its_script() {
    let calls = "          - deps: { extra: tools/check.sh }\n";
    let repo = repo(calls, "'sh \\<< parameters.extra >>'");
    if always_runs_warning(&repo).is_none() {
        editing_reruns(&repo, "tools/check.sh");
    }
}
