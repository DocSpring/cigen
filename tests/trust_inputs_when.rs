//! #768: a `run:` step inside a CircleCI `when:` or `unless:` takes `trust_inputs`, as a step at
//! the top of a job's or a command's steps does. The trust covers that step alone: the job still
//! reruns when one of its inputs changes, a step beside it that cigen refuses still fails the
//! config, and `trust_inputs` anywhere else inside a `when:` is still an error.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;

/// A step the grammar refuses (a command through a variable), harmless to run. Not `eval` or a
/// sourced script, which hash every file (#903).
const REFUSED: &str = "\"${CHECK:-true}\" restored";

/// A config whose command `restore_and_check` holds `steps` inside a `when:` on its parameter,
/// and whose job `test` calls it before reading `src/`.
fn config(steps: &str) -> String {
    format!(
        "provider: circleci\ncommands:\n  restore_and_check:\n    parameters:\n      \
         check: {{ type: boolean, default: true }}\n    steps:\n      - when:\n          \
         condition: << parameters.check >>\n          steps:\n{steps}workflows:\n  ci:\n    \
         jobs:\n      test:\n        image: cimg/base:current\n        inputs: ['src/**']\n        \
         steps:\n          - restore_and_check\n          \
         - run: {{ name: Run tests, command: cat src/lib.rs }}\n"
    )
}

/// The `when:`'s steps: one `run:` running `script`, with `trust_inputs: <reason>` if given.
fn checked(script: &str, reason: Option<&str>) -> String {
    let trust = reason.map_or_else(String::new, |reason| {
        format!("              trust_inputs: {reason}\n")
    });
    format!("            - run: {{ name: Check, command: {script:?} }}\n{trust}")
}

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n");
    repo
}

/// `validate --format json`: whether it's valid, and its errors.
fn validate(config: &str) -> (bool, Vec<Json>) {
    let repo = repo(config);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    let errors = report["errors"].as_array().cloned().unwrap_or_default();
    (report["valid"] == true, errors)
}

fn run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

/// Runs the pipeline at each commit `edits` makes, after the first, and says whether `test` ran
/// each time.
fn runs(config: &str, edits: &[(&str, &str)]) -> Vec<bool> {
    let repo = repo(config);
    repo.generate();
    let generated = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    assert!(!generated.contains("trust_inputs"), "{generated}");
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let sha = repo.commit("initial");
    let mut ran = vec![run(&mut sim, &sha).ran("test")];
    for (path, contents) in edits {
        repo.write(path, contents);
        if *path == ".cigen/config.yml" {
            repo.generate();
        }
        let sha = repo.commit("edit");
        ran.push(run(&mut sim, &sha).ran("test"));
    }
    ran
}

#[test]
fn a_trusted_step_inside_a_when_skips_and_reruns_on_its_inputs_its_step_and_its_reason() {
    let base = config(&checked(REFUSED, Some("only checks what the job restored")));
    let reason = config(&checked(REFUSED, Some("only checks the restored files")));
    let step = config(&checked(
        "\"${CHECK:-true}\" restored again",
        Some("only checks the restored files"),
    ));
    assert_eq!(
        runs(
            &base,
            &[
                ("README.md", "docs\n"),
                ("src/lib.rs", "pub fn two() {}\n"),
                ("README.md", "more docs\n"),
                (".cigen/config.yml", &reason),
                (".cigen/config.yml", &step),
                ("README.md", "even more docs\n"),
            ]
        ),
        [true, false, true, false, true, true, false]
    );
}

#[test]
fn the_trust_covers_its_own_step_alone() {
    // Untrusted, the step inside the `when:` is refused, at its own key path.
    let (valid, errors) = validate(&config(&checked(REFUSED, None)));
    assert!(!valid);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0]["code"], "refused_step", "{errors:?}");
    assert_eq!(
        errors[0]["path"],
        serde_json::json!([
            "commands",
            "restore_and_check",
            "steps",
            "0",
            "when",
            "steps",
            "0"
        ]),
        "{errors:?}"
    );

    // A refused step beside a trusted one is still refused.
    let steps = checked(REFUSED, Some("only checks what the job restored"))
        + &checked("\"${CHECK:-true}\" again", None);
    let (valid, errors) = validate(&config(&steps));
    assert!(!valid);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(
        errors[0]["path"],
        serde_json::json!([
            "commands",
            "restore_and_check",
            "steps",
            "0",
            "when",
            "steps",
            "1"
        ]),
        "{errors:?}"
    );
}

#[test]
fn a_trusted_step_inside_an_unless_in_a_jobs_own_steps_counts_too() {
    let config = format!(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: cimg/base:current\n        \
         inputs: ['src/**']\n        steps:\n          - unless:\n              condition: false\n              \
         steps:\n                - run: {{ name: Check, command: {REFUSED:?} }}\n                  \
         trust_inputs: only checks what the job restored\n          \
         - run: {{ name: Run tests, command: cat src/lib.rs }}\n"
    );
    let (valid, errors) = validate(&config);
    assert!(valid, "{errors:?}");
}

#[test]
fn trust_inputs_anywhere_else_inside_a_when_is_still_refused() {
    let trusted_run = checked(REFUSED, Some("only checks what the job restored"));
    let cases = [
        // On the `when:` itself, beside `condition` and `steps`.
        config(&trusted_run).replace(
            "          condition: << parameters.check >>\n",
            "          condition: << parameters.check >>\n          trust_inputs: covers the checks\n",
        ),
        // Beside `when:`, which makes the step a call to no command.
        config(&trusted_run).replace(
            "      - when:\n",
            "      - trust_inputs: covers the checks\n        when:\n",
        ),
        // Inside `run:`'s own mapping, where it would reach the provider.
        config(&format!(
            "            - run: {{ name: Check, command: {REFUSED:?}, trust_inputs: covers it }}\n"
        )),
        // On a command call inside the `when:`.
        config(&format!(
            "            - other: {{}}\n              trust_inputs: covers it\n{trusted_run}"
        ))
        .replace(
            "commands:\n",
            "commands:\n  other:\n    steps:\n      - run: echo other\n",
        ),
    ];
    for config in cases {
        let (valid, errors) = validate(&config);
        assert!(!valid, "{config}");
        assert!(
            errors.iter().any(|error| {
                error["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("trust_inputs"))
            }),
            "{config}\n{errors:?}"
        );
    }
}
