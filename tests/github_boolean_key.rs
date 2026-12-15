//! A `github:` block with a boolean key (#788). YAML 1.1 tools such as PyYAML read and write
//! `on` as `true`, so a config they wrote has `true:` where GitHub's `on:` belongs. cigen passed it
//! through and added its default `on:` beside it, so the workflow ran on the wrong triggers. A
//! boolean key in any `github:` block is an error that names it.

mod support;

use support::validate::validate;

const JOB: &str = "    jobs:\n      test:\n        image: ubuntu-latest\n        steps:\n          - run: echo hi\n";

#[track_caller]
fn refused(config: &str, at: &str) {
    let (valid, errors) = validate(config);
    assert!(!valid, "{config}");
    assert!(
        errors
            .iter()
            .any(|(code, path, message)| code == "boolean_github_key"
                && path == at
                && message.contains("`true`")
                && message.contains("`on:`")),
        "{config}: {errors:?}"
    );
}

#[test]
fn a_workflows_true_key_is_an_error() {
    refused(
        &format!(
            "provider: github\nworkflows:\n  ci:\n    github:\n      true:\n        push:\n          branches: [main]\n{JOB}"
        ),
        "workflows.ci.github",
    );
}

#[test]
fn a_jobs_and_the_projects_boolean_keys_are_errors() {
    refused(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         github:\n          true: {}\n        steps:\n          - run: echo hi\n",
        "workflows.ci.jobs.test.github",
    );
    refused(
        &format!("provider: github\ngithub:\n  true: {{}}\nworkflows:\n  ci:\n{JOB}"),
        "github",
    );
}

/// `on:` as written, and quoted, are GitHub's triggers as before.
#[test]
fn on_written_or_quoted_still_generates() {
    for key in ["on", "\"on\""] {
        let (valid, errors) = validate(&format!(
            "provider: github\nworkflows:\n  ci:\n    github:\n      {key}:\n        push:\n          branches: [main]\n{JOB}"
        ));
        assert!(valid, "{key}: {errors:?}");
    }
}
