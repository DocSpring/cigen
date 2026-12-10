//! A `gate_name` another check of the repository could report under (#577, review round 1).
//! Branch protection matches a required check by name, across every workflow and ignoring case,
//! so each case below would let a check that isn't the gate pass the rule: each must be refused,
//! by the names cigen generates, not the config's keys.

mod support;

use support::validate::validate;

/// Workflow `ci` (planned, with `gate_name`) with job `test`, its `test` keys `test_extra`, and
/// more `jobs` and `workflows` after it.
fn config(gate_name: &str, ci_keys: &str, test_extra: &str, jobs: &str, workflows: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n{ci_keys}    planner:\n      gate_name: \
         {gate_name}\n    jobs:\n      test:\n        image: rust:latest\n        inputs: ['src/**']\n\
         {test_extra}        steps:\n          - run: cargo test\n{jobs}{workflows}"
    )
}

/// A job `id` that runs `echo`, with `extra` keys.
fn job(id: &str, extra: &str) -> String {
    format!(
        "      {id}:\n        image: rust:latest\n{extra}        steps:\n          - run: echo hi\n"
    )
}

/// `config` is refused with `invalid_gate_name`, with `text` in the message.
fn refused(config: &str, text: &str) {
    let (ok, errors) = validate(config);
    assert!(!ok, "{config}");
    let found = errors
        .iter()
        .find(|(code, _, _)| code == "invalid_gate_name")
        .unwrap_or_else(|| panic!("no invalid_gate_name for:\n{config}\n{errors:?}"));
    assert!(found.2.contains(text), "{text}: {errors:?}");
}

#[test]
fn a_staged_jobs_generated_id_is_compared() {
    // `check/ci-required` is generated as `ci-required`.
    refused(
        &config("ci-required", "", "", &job("check/ci-required", ""), ""),
        "job `ci-required`",
    );
    // With `stage_prefix`, as `check_ci-required`.
    refused(
        &config(
            "check_ci-required",
            "    stage_prefix: true\n",
            "",
            &job("check/ci-required", ""),
            "",
        ),
        "job `check_ci-required`",
    );
}

#[test]
fn a_matrix_instance_is_compared() {
    refused(
        &config(
            "test-a",
            "",
            "        matrix:\n          x: [a, b]\n",
            "",
            "",
        ),
        "job `test-a`",
    );
}

#[test]
fn a_github_matrix_check_is_compared() {
    let matrix =
        "        github:\n          strategy:\n            matrix:\n              x: [a, b]\n";
    // GitHub's default: `<id> (<values>)`.
    refused(&config("test (a)", "", matrix, "", ""), "GitHub matrix");
    // A name with `${{ }}` matches whatever the expression gives.
    let named = "        github:\n          name: \"test (${{ matrix.x }})\"\n          strategy:\n            \
                 matrix:\n              x: [a, b]\n";
    refused(&config("test (a)", "", named, "", ""), "job `test`");
    let expression = job(
        "lint",
        "        github:\n          name: \"lint-${{ github.ref_name }}\"\n",
    );
    refused(&config("lint-main", "", "", &expression, ""), "job `lint`");
}

#[test]
fn a_stand_ins_check_is_compared() {
    let extra = "        when_skipped:\n          steps:\n            - run: echo skipped\n        github:\n          \
                 name: Tests\n";
    refused(&config("Tests (skipped)", "", extra, "", ""), "stand-in");
}

#[test]
fn the_names_cigen_reserves_are_refused() {
    for name in [
        "cigen_plan",
        "cigen_skipped_test",
        "cigen_gate",
        "CIGEN_gate_docs",
    ] {
        refused(&config(name, "", "", "", ""), "starts with `cigen_`");
    }
    // Another workflow's gate, by its default id.
    let docs = "  docs:\n    skip: planner\n    jobs:\n      build:\n        image: rust:latest\n        inputs: \
                ['src/**']\n        steps:\n          - run: cargo doc\n";
    refused(
        &config("cigen_gate_docs", "", "", "", docs),
        "starts with `cigen_`",
    );
}

#[test]
fn names_compare_ignoring_case_and_spaces_at_the_ends() {
    // A job id or name that differs only in case.
    refused(&config("Test", "", "", "", ""), "job `test`");
    let spaced = job(
        "other",
        "        github:\n          name: \" ci-required\"\n",
    );
    refused(&config("ci-required", "", "", &spaced, ""), "job `other`");
    // Two gates.
    let docs = "  docs:\n    skip: planner\n    planner:\n      gate_name: CI-Required\n    jobs:\n      build:\n        \
                image: rust:latest\n        inputs: ['src/**']\n        steps:\n          - run: cargo doc\n";
    refused(
        &config("ci-required", "", "", "", docs),
        "both name their gate",
    );
}

#[test]
fn a_job_in_another_workflow_is_compared() {
    let other = "  other:\n    jobs:\n      lint:\n        image: rust:latest\n        steps:\n          - run: echo lint\n";
    refused(&config("lint", "", "", "", other), "in workflow `other`");
}

#[test]
fn spaces_at_the_ends_and_control_characters_are_refused() {
    for name in [
        "\"ci-required \"",
        "\" ci-required\"",
        "\"ci\\trequired\"",
        "\"ci\\nrequired\"",
    ] {
        refused(&config(name, "", "", "", ""), "control character");
    }
}

#[test]
fn a_name_no_check_reports_under_is_valid() {
    let matrix = "        github:\n          name: Tests\n          strategy:\n            matrix:\n              x: [a, b]\n";
    let (ok, errors) = validate(&config("ci-required", "", matrix, &job("lint", ""), ""));
    assert!(ok, "{errors:?}");
}
