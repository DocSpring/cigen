use super::{Edit, apply};
use crate::analyze::positions::Seg;
use crate::analyze::rule::EditOp;
use serde_yaml::Value;

fn edit(op: EditOp, path: &[&str], value: Option<&str>, before: Option<&str>) -> Edit {
    let segs: Vec<Seg> = path
        .iter()
        .map(|seg| match seg.parse() {
            Ok(index) => Seg::Index(index),
            Err(_) => Seg::Key(seg.to_string()),
        })
        .collect();
    Edit {
        op,
        file: "ci.yml".into(),
        path: Vec::new(),
        value: value.map(|value| serde_yaml::from_str::<Value>(value).unwrap()),
        before: before.map(String::from),
        segs,
    }
}

const WORKFLOW: &str = "# CI\non: push\n\njobs:\n  test: # the tests\n    runs-on: ubuntu-latest\n    steps:\n    - uses: actions/setup-node@v4\n      with:\n        node-version: 22 # LTS\n    - uses: actions/checkout@v4\n      with:\n        fetch-depth: 0\n    - run: make\n\n# end\n";

fn applied(edit: &Edit) -> String {
    apply(WORKFLOW, edit, None).unwrap().expect("placed")
}

#[test]
fn set_adds_a_key_before_a_sibling_keeping_comments() {
    let out = applied(&edit(
        EditOp::Set,
        &["concurrency"],
        Some("{group: g, cancel-in-progress: true}"),
        Some("jobs"),
    ));
    assert_eq!(
        out,
        WORKFLOW.replace(
            "\njobs:",
            "\nconcurrency:\n  group: g\n  cancel-in-progress: true\njobs:"
        )
    );
}

#[test]
fn set_appends_after_an_indentless_sequence() {
    let out = applied(&edit(
        EditOp::Set,
        &["jobs", "test", "timeout-minutes"],
        Some("30"),
        None,
    ));
    assert!(
        out.contains("    - run: make\n    timeout-minutes: 30\n\n# end\n"),
        "{out}"
    );
    serde_yaml::from_str::<Value>(&out).unwrap();
}

#[test]
fn set_creates_missing_parents_and_fills_existing_ones() {
    let out = applied(&edit(
        EditOp::Set,
        &["jobs", "test", "steps", "0", "with", "cache"],
        Some("npm"),
        None,
    ));
    assert!(
        out.contains("        node-version: 22 # LTS\n        cache: npm\n"),
        "{out}"
    );
    let out = applied(&edit(
        EditOp::Set,
        &["jobs", "test", "steps", "2", "with", "cache"],
        Some("npm"),
        None,
    ));
    assert!(
        out.contains("    - run: make\n      with:\n        cache: npm\n"),
        "{out}"
    );
    let out = applied(&edit(
        EditOp::Set,
        &["jobs", "test", "runs-on"],
        Some("ubuntu-24.04"),
        None,
    ));
    assert!(out.contains("    runs-on: ubuntu-24.04\n"), "{out}");
}

#[test]
fn remove_takes_an_only_key_with_its_parent() {
    let out = applied(&edit(
        EditOp::Remove,
        &["jobs", "test", "steps", "1", "with", "fetch-depth"],
        None,
        None,
    ));
    assert!(
        out.contains("    - uses: actions/checkout@v4\n    - run: make\n"),
        "{out}"
    );
    let out = applied(&edit(
        EditOp::Remove,
        &["jobs", "test", "runs-on"],
        None,
        None,
    ));
    assert!(!out.contains("runs-on"), "{out}");
}

#[test]
fn pin_replaces_the_ref_and_keeps_it_as_a_comment() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let resolve = |uses: &str| {
        assert_eq!(uses, "actions/checkout@v4");
        Ok(sha.to_string())
    };
    let out = apply(
        WORKFLOW,
        &edit(
            EditOp::Pin,
            &["jobs", "test", "steps", "1", "uses"],
            None,
            None,
        ),
        Some(&resolve),
    )
    .unwrap()
    .unwrap();
    assert!(
        out.contains(&format!("    - uses: actions/checkout@{sha} # v4\n")),
        "{out}"
    );
}

#[test]
fn an_edit_it_cant_place_exactly_is_declined() {
    let flow = "jobs:\n  a: {runs-on: x}\n";
    let set = edit(
        EditOp::Set,
        &["jobs", "a", "timeout-minutes"],
        Some("5"),
        None,
    );
    assert_eq!(apply(flow, &set, None).unwrap(), None);
    // A mapping where a scalar is expected.
    assert_eq!(
        apply(
            WORKFLOW,
            &edit(EditOp::Set, &["jobs", "test"], Some("x"), None),
            None
        )
        .unwrap(),
        None
    );
    // No such sequence item.
    let missing = edit(
        EditOp::Set,
        &["jobs", "test", "steps", "9", "with", "cache"],
        Some("npm"),
        None,
    );
    assert_eq!(apply(WORKFLOW, &missing, None).unwrap(), None);
    // A pin without a resolver.
    let pin = edit(
        EditOp::Pin,
        &["jobs", "test", "steps", "1", "uses"],
        None,
        None,
    );
    assert_eq!(apply(WORKFLOW, &pin, None).unwrap(), None);
}

/// The value at `path` in `text`'s document.
fn value_at(text: &str, path: &[&str]) -> Option<Value> {
    let mut value: Value = serde_yaml::from_str(text).ok()?;
    for seg in path {
        value = match seg.parse::<usize>() {
            Ok(index) => value.as_sequence()?.get(index)?.clone(),
            Err(_) => value.as_mapping()?.get(*seg)?.clone(),
        };
    }
    Some(value)
}

#[test]
fn set_after_a_block_scalar_lands_after_its_last_line() {
    let text = "on: push\njobs:\n  test:\n    steps:\n      - uses: a/b@v1\n        env:\n          NOTE: |\n            first\n            # part of the value\n      - uses: a/c@v1\n        with:\n          node-version: 20\n          url: >-\n            https://example.test/\n\n            #fragment\n      - run: echo\n";
    for (step, key) in [("0", "with"), ("1", "with")] {
        let out = apply(
            text,
            &edit(
                EditOp::Set,
                &["jobs", "test", "steps", step, key, "cache"],
                Some("npm"),
                None,
            ),
            None,
        )
        .unwrap()
        .expect("placed");
        assert_eq!(
            value_at(&out, &["jobs", "test", "steps", step, "with", "cache"]),
            Some(Value::from("npm")),
            "{out}"
        );
        for path in [
            &["jobs", "test", "steps", "0", "env", "NOTE"][..],
            &["jobs", "test", "steps", "1", "with", "url"][..],
        ] {
            assert_eq!(value_at(&out, path), value_at(text, path), "{out}");
        }
    }
}

#[test]
fn remove_never_merges_a_step_into_the_one_before() {
    for text in [
        "on: push\njobs:\n  test:\n    steps:\n      - run: echo first\n      - with:\n          fetch-depth: 0\n        uses: actions/checkout@v4\n      - run: echo last\n",
        "on: push\njobs:\n  test:\n    steps:\n      - uses: actions/setup-go@v5\n      - with:\n          fetch-depth: 0\n        uses: actions/checkout@v4\n",
    ] {
        let remove = edit(
            EditOp::Remove,
            &["jobs", "test", "steps", "1", "with", "fetch-depth"],
            None,
            None,
        );
        if let Some(out) = apply(text, &remove, None).unwrap() {
            let steps = value_at(&out, &["jobs", "test", "steps"]).expect("parses");
            assert_eq!(
                steps.as_sequence().unwrap().len(),
                value_at(text, &["jobs", "test", "steps"])
                    .unwrap()
                    .as_sequence()
                    .unwrap()
                    .len(),
                "{out}"
            );
        }
    }
}

#[test]
fn an_edit_that_would_break_an_anchor_or_change_its_aliases_is_declined() {
    let text = "on: push\njobs:\n  a: &job\n    runs-on: x\n    steps: &steps\n      - &co\n        uses: actions/checkout@v4\n        with: &w\n          fetch-depth: 0\n  b: *job\n  d:\n    runs-on: x\n    steps:\n      - uses: actions/checkout@v4\n        with: *w\n";
    for change in [
        edit(
            EditOp::Remove,
            &["jobs", "a", "steps", "0", "with", "fetch-depth"],
            None,
            None,
        ),
        edit(
            EditOp::Set,
            &["jobs", "a", "timeout-minutes"],
            Some("5"),
            None,
        ),
    ] {
        assert_eq!(apply(text, &change, None).unwrap(), None);
    }
}

#[test]
fn a_crlf_file_takes_no_edits() {
    let text = WORKFLOW.replace('\n', "\r\n");
    let remove = edit(
        EditOp::Remove,
        &["jobs", "test", "steps", "1", "with", "fetch-depth"],
        None,
        None,
    );
    assert_eq!(apply(&text, &remove, None).unwrap(), None);
}

#[test]
fn a_pin_keeps_a_comment_that_was_there() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let resolve = |_: &str| Ok(sha.to_string());
    let text = "on: push\njobs:\n  t:\n    steps:\n      - uses: a/b@v1 # pinned for the fix in 1.2\n      - uses: a/c@v2 # v2\n";
    let pin = |index: &str| {
        edit(
            EditOp::Pin,
            &["jobs", "t", "steps", index, "uses"],
            None,
            None,
        )
    };
    let out = apply(text, &pin("0"), Some(&resolve)).unwrap().unwrap();
    assert!(
        out.contains(&format!("a/b@{sha} # v1 # pinned for the fix in 1.2\n")),
        "{out}"
    );
    let out = apply(text, &pin("1"), Some(&resolve)).unwrap().unwrap();
    assert!(out.contains(&format!("a/c@{sha} # v2\n")), "{out}");
}
