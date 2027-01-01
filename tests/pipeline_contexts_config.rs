//! #1119: a `circleci: { context }` entry with `when:` is checked as a job's `triggers:` are. It
//! may only narrow its workflow's triggers, and an unknown key or form is an error. `trust:` must
//! be a reason.

mod support;

use support::validate::validate;

fn config(entry: &str, triggers: &str) -> String {
    format!(
        "provider: circleci
workflows:
  ci:
{triggers}    jobs:
      lint:
        image: cimg/base:current
        inputs: ['src/**']
        circleci:
          context:
            - shared
            - {entry}
        steps:
          - run: echo lint
"
    )
}

const TRIGGERS: &str = "    triggers:\n      pushes: ['**']\n      schedules:\n        - { name: nightly, cron: '0 3 * * *' }\n";

/// The errors' messages (with their fixes), for a config that must fail.
fn errors(entry: &str, triggers: &str) -> Vec<String> {
    let (ok, errors) = validate(&config(entry, triggers));
    assert!(!ok, "{entry}: {errors:?}");
    errors.into_iter().map(|(_, _, message)| message).collect()
}

#[test]
fn a_when_that_narrows_the_workflow_is_valid() {
    for entry in [
        "{ name: signing, when: { pushes: ['**', '!main'] } }",
        "{ name: signing, when: { schedules: [nightly] } }",
        "{ name: signing, when: { pushes: [main] }, trust: 'signs only' }",
        "{ name: signing }",
    ] {
        let (ok, errors) = validate(&config(entry, TRIGGERS));
        assert!(ok, "{entry}: {errors:?}");
    }
}

#[test]
fn a_when_the_workflow_cant_take_is_an_error() {
    for (entry, says) in [
        ("{ name: signing, when: { schedules: [weekly] } }", "weekly"),
        ("{ name: signing, when: { tags: ['v*'] } }", "tags"),
        ("{ name: signing, when: { manual: true } }", "manual"),
        ("{ name: signing, when: { branches: [main] } }", "branches"),
        ("{ name: signing, when: [main] }", "when"),
        (
            "{ name: signing, when: { pushes: [main] }, color: red }",
            "color",
        ),
        ("{ when: { pushes: [main] } }", "name"),
    ] {
        let found = errors(entry, TRIGGERS);
        assert!(
            found.iter().any(|message| message.contains(says)),
            "{entry}: {found:?}"
        );
    }
}

#[test]
fn a_when_without_workflow_triggers_is_an_error() {
    let found = errors("{ name: signing, when: { pushes: [main] } }", "");
    assert!(
        found.iter().any(|message| message.contains("triggers")),
        "{found:?}"
    );
}

#[test]
fn trust_must_be_a_reason() {
    for trust in ["''", "' '", "3", "~"] {
        let entry = format!("{{ name: signing, when: {{ pushes: [main] }}, trust: {trust} }}");
        let found = errors(&entry, TRIGGERS);
        assert!(
            found.iter().any(|message| message.contains("trust")),
            "{entry}: {found:?}"
        );
    }
}

#[test]
fn a_matrix_job_with_a_when_is_an_error() {
    let config = config("{ name: signing, when: { pushes: [main] } }", TRIGGERS).replace(
        "        inputs: ['src/**']\n",
        "        inputs: ['src/**']\n        matrix:\n          ruby: ['3.3', '3.4']\n",
    );
    let (ok, errors) = validate(&config);
    assert!(!ok, "{errors:?}");
    assert!(
        errors.iter().any(|(_, _, message)| message.contains("matrix") && message.contains("job of its own")),
        "{errors:?}"
    );
}
