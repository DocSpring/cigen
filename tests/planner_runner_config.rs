//! `planner: { runs_on: … }`, the runner of the planner and the gate, at the top level or on a
//! workflow. A runner whose planner can't be trusted to hash as the jobs do (Windows, one an
//! expression picks) and a setting nothing uses are config errors that say what to write.

mod support;

use support::validate::validate;

/// A config with `top` (top-level keys), a workflow `ci` with `skip` and `workflow` (its keys).
fn config(top: &str, skip: &str, workflow: &str) -> String {
    format!(
        "provider: github\n{top}workflows:\n  ci:\n    skip: {skip}\n{workflow}    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n        steps:\n          - run: cargo test\n"
    )
}

#[test]
fn a_runner_label_or_labels_at_either_level_are_valid() {
    for top in [
        "planner:\n  runs_on: ubuntu-24.04-arm\n",
        "planner:\n  runs_on: [self-hosted, linux]\n",
        // Words that only contain `mac` or `win` name no OS.
        "planner:\n  runs_on: [self-hosted, machine-1, winterfell]\n",
    ] {
        assert_eq!(
            validate(&config(top, "planner", "")),
            (true, vec![]),
            "{top}"
        );
    }
    let workflow = "    planner:\n      runs_on: blacksmith-4vcpu-ubuntu-2404\n";
    assert_eq!(validate(&config("", "planner", workflow)), (true, vec![]));
}

#[test]
fn a_runner_the_planner_cant_hash_on_is_refused() {
    let cases = [
        ("windows-latest", "Windows"),
        ("[self-hosted, Windows]", "Windows"),
        ("macos-15", "macOS"),
        ("[self-hosted, macOS]", "macOS"),
        ("self-hosted-macos-arm64", "macOS"),
        ("[self-hosted, mac-mini]", "macOS"),
        ("osx-arm64", "macOS"),
        ("[self-hosted, Darwin]", "macOS"),
        ("self-hosted-windows", "Windows"),
        ("[self-hosted, win64]", "Windows"),
        ("'${{ vars.RUNNER }}'", "expression"),
        ("ubuntu:24.04", "container image"),
    ];
    for (runs_on, says) in cases {
        let (top, workflow) = (
            format!("planner:\n  runs_on: {runs_on}\n"),
            format!("    planner:\n      runs_on: {runs_on}\n"),
        );
        let (ok, errors) = validate(&config(&top, "planner", ""));
        assert!(!ok, "{runs_on}");
        assert_eq!(errors.len(), 1, "{runs_on}: {errors:?}");
        let (code, path, message) = &errors[0];
        assert_eq!(code, "invalid_planner_runner", "{runs_on}");
        assert_eq!(path, "planner.runs_on");
        assert!(message.contains(says), "{runs_on}: {message}");

        let (ok, errors) = validate(&config("", "planner", &workflow));
        assert!(!ok, "{runs_on}");
        assert_eq!(errors[0].1, "workflows.ci.planner.runs_on", "{errors:?}");
    }
}

#[test]
fn a_planner_setting_nothing_uses_is_refused() {
    let (ok, errors) = validate(&config(
        "planner:\n  runs_on: ubuntu-24.04-arm\n",
        "in_job",
        "",
    ));
    assert!(!ok);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].0, "unused_planner");
    assert_eq!(errors[0].1, "planner");

    let workflow = "    planner:\n      runs_on: ubuntu-24.04-arm\n";
    let (ok, errors) = validate(&config("", "in_job", workflow));
    assert!(!ok);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].0, "unused_planner");
    assert_eq!(errors[0].1, "workflows.ci.planner");
}

#[test]
fn a_misspelt_key_says_what_to_write() {
    let (ok, errors) = validate(&config("planner:\n  runs-on: macos-15\n", "planner", ""));
    assert!(!ok);
    let (code, _, message) = &errors[0];
    assert_eq!(code, "unknown_key", "{errors:?}");
    assert!(message.contains("runs_on"), "{message}");
}

/// A CircleCI config with `top` (top-level keys) and a workflow `ci` with `workflow` (its keys).
fn circleci(top: &str, workflow: &str) -> String {
    format!(
        "provider: circleci\n{top}workflows:\n  ci:\n{workflow}    jobs:\n      test:\n        \
         image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          - run: make test\n"
    )
}

/// On CircleCI the setup job plans every workflow: a top-level `planner: { checkout: sparse }` is
/// its checkout. A runner label, a workflow's own `planner:` and a planner that changes nothing
/// are refused, each saying what to write.
#[test]
fn on_circleci_the_top_level_planner_sets_the_setup_checkout() {
    assert_eq!(
        validate(&circleci("planner:\n  checkout: sparse\n", "")),
        (true, vec![])
    );
    let cases = [
        (
            circleci(
                "planner:\n  checkout: sparse\n  runs_on: ubuntu-24.04-arm\n",
                "",
            ),
            "planner.runs_on",
            "names a GitHub Actions runner",
        ),
        (
            circleci(
                "planner:\n  checkout: sparse\n  runs_on: ubuntu-latest\n",
                "",
            ),
            "planner.runs_on",
            "names a GitHub Actions runner",
        ),
        (
            circleci("", "    planner:\n      checkout: sparse\n"),
            "workflows.ci.planner",
            "one setup job plans every workflow",
        ),
        (
            circleci("planner:\n  checkout: full\n", ""),
            "planner",
            "no workflow uses the top-level `planner:`",
        ),
    ];
    for (config, at, says) in cases {
        let (ok, errors) = validate(&config);
        assert!(!ok, "{config}");
        assert_eq!(errors.len(), 1, "{config}: {errors:?}");
        let (code, path, message) = &errors[0];
        assert_eq!(code, "unused_planner", "{config}");
        assert_eq!(path, at, "{config}");
        assert!(message.contains(says), "{message}");
    }
}

/// With both providers, a workflow's planner may set its runner, but not a `checkout:` other
/// than the top-level one: CircleCI's setup job reads only the top level's.
#[test]
fn with_both_providers_a_workflow_checkout_must_match_the_top_level() {
    let both = |top: &str, workflow: &str| {
        format!(
            "provider: [github, circleci]\n{top}workflows:\n  ci:\n    skip: planner\n{workflow}    \
             jobs:\n      test:\n        image: cimg/base:current\n        \
             inputs: ['src/**']\n        steps:\n          - run: make test\n"
        )
    };
    for config in [
        both("", "    planner:\n      runs_on: ubuntu-24.04-arm\n"),
        // A workflow's `planner:` sets each key it names; `checkout:` still comes from the top.
        both(
            "planner:\n  checkout: sparse\n",
            "    planner:\n      runs_on: ubuntu-24.04-arm\n",
        ),
        both(
            "planner:\n  checkout: sparse\n",
            "    planner:\n      checkout: sparse\n",
        ),
    ] {
        let (ok, errors) = validate(&config);
        assert!(ok, "{config}: {errors:?}");
    }
    for config in [
        both("", "    planner:\n      checkout: sparse\n"),
        both(
            "planner:\n  checkout: sparse\n",
            "    planner:\n      checkout: full\n",
        ),
    ] {
        let (ok, errors) = validate(&config);
        assert!(!ok, "{config}");
        assert_eq!(errors.len(), 1, "{config}: {errors:?}");
        let (code, path, message) = &errors[0];
        assert_eq!(code, "unused_planner", "{config}");
        assert_eq!(path, "workflows.ci.planner.checkout", "{config}");
        assert!(message.contains("top-level"), "{message}");
    }
}
