//! The `{ include, exclude }` mapping's errors (#364's review): each names the key or the value
//! that's wrong, and points at the `inputs` or the input group it's in.

mod support;

use std::path::Path;

fn validate(dir: &Path, cigen: &str) -> String {
    std::fs::write(dir.join("cigen.yml"), cigen).unwrap();
    let output = support::cigen()
        .arg("validate")
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

fn job(inputs: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      check:\n        image: ubuntu-latest\n        inputs: {inputs}\n        steps:\n          - run: make\n"
    )
}

fn group(inputs: &str) -> String {
    format!(
        "provider: github\ninput_groups:\n  core: {inputs}\nworkflows:\n  ci:\n    jobs:\n      check:\n        image: ubuntu-latest\n        inputs: ['@core']\n        steps:\n          - run: make\n"
    )
}

#[test]
fn an_unknown_key_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let stderr = validate(dir.path(), &job("{ include: ['**'], excludes: [d/**] }"));
    assert!(stderr.contains("`excludes` isn't a key here"), "{stderr}");
    assert!(
        stderr.contains("(at workflows.ci.jobs.check.inputs)"),
        "{stderr}"
    );
}

#[test]
fn a_lone_string_says_to_write_a_list() {
    let dir = tempfile::tempdir().unwrap();
    let stderr = validate(dir.path(), &job("{ include: '**', exclude: [d/**] }"));
    assert!(
        stderr.contains("`include` takes a list of globs, not one string"),
        "{stderr}"
    );
    assert!(stderr.contains("`include: ['**']`"), "{stderr}");
}

#[test]
fn a_value_that_isnt_a_glob_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let stderr = validate(dir.path(), &job("{ include: ['**'], exclude: [3] }"));
    assert!(
        stderr.contains("`exclude` takes a list of globs, and `3` isn't one"),
        "{stderr}"
    );
}

#[test]
fn an_error_in_an_input_group_says_which_group() {
    let dir = tempfile::tempdir().unwrap();
    let stderr = validate(dir.path(), &group("{ include: ['**'], exclude: [] }"));
    assert!(stderr.contains("`exclude` is empty"), "{stderr}");
    assert!(stderr.contains("(at input_groups.core)"), "{stderr}");
}

#[test]
fn a_mapping_error_points_at_the_jobs_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let stderr = validate(dir.path(), &job("{ exclude: [d/**] }"));
    assert!(stderr.contains("`include` is empty"), "{stderr}");
    assert!(
        stderr.contains("(at workflows.ci.jobs.check.inputs)"),
        "{stderr}"
    );
}
