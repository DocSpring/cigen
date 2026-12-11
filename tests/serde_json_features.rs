//! serde_json's `arbitrary_precision` feature must stay off in cigen's build.
//!
//! Cargo turns a feature on for every crate that shares a dependency, so a new dependency that
//! asks for it switches it on for all of cigen. Under it, a `serde_json::Number` serialized by
//! anything but serde_json (`serde_yaml`, the analyzer's CEL facts) becomes a private wrapper
//! map, and numbers parsed from text keep their spelling: an analyzer rule that compares a count
//! with 0 stopped matching, silently, and canonical JSON (what hashes read) could change. This
//! fails first instead. A dependency that needs the feature has to live outside this build, as
//! the Starlark evaluator does (#648).

use serde_json::json;

#[test]
fn a_json_number_serializes_as_a_number_through_other_formats() {
    let yaml = serde_yaml::to_value(json!({"count": 0, "ratio": 0.5})).unwrap();
    assert_eq!(
        yaml["count"],
        serde_yaml::Value::Number(0.into()),
        "serde_json's arbitrary_precision feature is on: {yaml:?}"
    );
    assert_eq!(yaml["ratio"], serde_yaml::Value::Number(0.5.into()));
}

#[test]
fn a_parsed_number_is_read_as_its_value_not_its_spelling() {
    let value: serde_json::Value = serde_json::from_str("[1e3, 1.50]").unwrap();
    assert_eq!(
        value.to_string(),
        "[1000.0,1.5]",
        "serde_json's arbitrary_precision feature is on"
    );
}
