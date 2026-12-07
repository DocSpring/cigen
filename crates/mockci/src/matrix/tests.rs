use super::*;
use crate::expr::Status;

fn scope(needs: Value) -> Scope {
    Scope {
        contexts: Value::object([("needs", needs), ("github", Value::object::<&str>([]))]),
        status: Status::Success,
        cancelled: false,
        workspace: None,
    }
}

fn strategy(yaml: &str) -> Strategy {
    Strategy {
        matrix: serde_yaml::from_str(yaml).unwrap(),
        fail_fast: None,
    }
}

/// Each entry as `key=value` pairs, in order.
fn names(yaml: &str) -> Vec<String> {
    strategy(yaml)
        .entries(&scope(Value::Null))
        .unwrap()
        .iter()
        .map(|entry| {
            (entry.values.iter())
                .map(|(key, value)| format!("{key}={}", value.to_interpolated_string()))
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect()
}

#[test]
fn axes_combine_in_the_order_written() {
    assert_eq!(
        names("{ os: [linux, mac], node: [20, 22] }"),
        [
            "os=linux,node=20",
            "os=linux,node=22",
            "os=mac,node=20",
            "os=mac,node=22"
        ]
    );
}

#[test]
fn exclude_removes_every_combination_it_matches() {
    assert_eq!(
        names("{ os: [linux, mac], node: [20, 22], exclude: [{ os: mac }] }"),
        ["os=linux,node=20", "os=linux,node=22"]
    );
}

/// GitHub's documented example: an include that matches original values extends those
/// entries; one that would overwrite an original value is an entry of its own; a key only
/// includes add can be overwritten by a later include.
#[test]
fn include_extends_matching_entries_or_adds_its_own() {
    assert_eq!(
        names(
            "{ fruit: [apple, pear], animal: [cat, dog], include: [\
             { color: green }, { color: pink, animal: cat }, { fruit: apple, shape: circle }, \
             { fruit: banana }, { fruit: banana, animal: cat }] }"
        ),
        [
            "fruit=apple,animal=cat,color=pink,shape=circle",
            "fruit=apple,animal=dog,color=green,shape=circle",
            "fruit=pear,animal=cat,color=pink",
            "fruit=pear,animal=dog,color=green",
            "fruit=banana",
            "fruit=banana,animal=cat",
        ]
    );
}

#[test]
fn include_alone_gives_its_entries() {
    assert_eq!(
        names("{ include: [{ shard: a }, { shard: b }] }"),
        ["shard=a", "shard=b"]
    );
}

#[test]
fn a_matrix_from_a_jobs_output() {
    let needs = Value::object([(
        "gen",
        Value::object([(
            "outputs",
            Value::object([("matrix", Value::string(r#"{"shard":["a","b","c"]}"#))]),
        )]),
    )]);
    let entries = strategy("${{ fromJson(needs.gen.outputs.matrix) }}")
        .entries(&scope(needs))
        .unwrap();
    let jobs: Vec<String> = entries
        .iter()
        .map(|entry| entry.job_name("tests"))
        .collect();
    assert_eq!(jobs, ["tests (a)", "tests (b)", "tests (c)"]);
    assert_eq!(
        entries[1].context(),
        Value::object([("shard", Value::string("b"))])
    );
}

/// A skipped generator leaves its output empty: GitHub fails the job without entries.
#[test]
fn a_matrix_that_cant_be_evaluated_or_is_empty_is_an_error() {
    let needs = |matrix: &str| {
        Value::object([(
            "gen",
            Value::object([(
                "outputs",
                Value::object([("matrix", Value::string(matrix))]),
            )]),
        )])
    };
    let run = |matrix: &str| {
        strategy("${{ fromJson(needs.gen.outputs.matrix) }}")
            .entries(&scope(needs(matrix)))
            .map(|entries| entries.len())
    };
    assert!(run("").is_err());
    let error = format!("{:#}", run(r#"{"shard":[]}"#).unwrap_err());
    assert!(error.contains("no entries"), "{error}");
    assert_eq!(run(r#"{"shard":["a"]}"#).unwrap(), 1);
}

#[test]
fn fail_fast_defaults_to_true() {
    let mut strategy = strategy("{ shard: [a] }");
    assert!(strategy.fail_fast(&scope(Value::Null)).unwrap());
    strategy.fail_fast = Some(serde_yaml::Value::Bool(false));
    assert!(!strategy.fail_fast(&scope(Value::Null)).unwrap());
}
