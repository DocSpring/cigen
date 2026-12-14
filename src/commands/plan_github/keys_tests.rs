use super::{Keys, split};

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

fn pairs(values: &[(&str, &str)]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

#[test]
fn a_key_is_a_number_after_the_name() {
    assert_eq!(split("build").unwrap(), ("build", None));
    assert_eq!(split("build#12").unwrap(), ("build", Some("12")));
    for bad in ["build#", "#3", "build#x", "build#3#4"] {
        assert!(split(bad).is_err(), "{bad}");
    }
}

#[test]
fn each_job_named_output_goes_under_its_key() {
    let keys = Keys::of(&strings(&[
        "core-build---aarch64-macos#0:core-build=d8@fb",
        "test#1",
        "lint:lint",
    ]))
    .unwrap();
    let outputs = keys.apply(pairs(&[
        ("hash_core-build---aarch64-macos", "abc"),
        ("node_releases_core-build---aarch64-macos", "{}"),
        ("plan_test", "skip"),
        ("queued_test", "true"),
        ("passed_sha_test", "0123"),
        // No key: its name, as before.
        ("plan_lint", "run"),
        // Not named after a job.
        ("plans", "{\"test\":\"skip\"}"),
    ]));
    assert_eq!(
        outputs,
        pairs(&[
            ("hash_0", "abc"),
            ("node_releases_0", "{}"),
            ("plan_1", "skip"),
            ("queued_1", "true"),
            ("passed_sha_1", "0123"),
            ("plan_lint", "run"),
            ("plans", "{\"test\":\"skip\"}"),
        ])
    );
}

#[test]
fn two_jobs_under_one_key_are_refused() {
    let error = Keys::of(&strings(&["a#0", "b#0"])).err().unwrap();
    assert!(
        error
            .to_string()
            .contains("gives `a` and `b` the same key `0`"),
        "{error}"
    );
}
