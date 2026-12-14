use super::reads::{expressions, reads_need};
use super::*;

/// The names GitHub gave each entry on 13 December 2026: a name with an expression as written,
/// otherwise the name (or the job's id) and the values it shows.
#[test]
fn each_part_is_named_as_github_named_its_entry() {
    let shown = ["os".to_string(), "python-version".to_string()];
    assert_eq!(
        check_name("test", None, &shown).unwrap(),
        "test (${{ matrix.os }}, ${{ matrix.python-version }})"
    );
    let named = Value::String("Static".into());
    assert_eq!(
        check_name("test", Some(&named), &shown[..1]).unwrap(),
        "Static (${{ matrix.os }})"
    );
    let templated = Value::String("Test on ${{ matrix.os }}".into());
    assert_eq!(
        check_name("test", Some(&templated), &shown).unwrap(),
        "Test on ${{ matrix.os }}"
    );
    assert!(check_name("test", Some(&Value::Bool(true)), &shown).is_err());
}

#[test]
fn only_text_whole_numbers_and_booleans_become_rows() {
    let entry = |yaml: &str| serde_yaml::from_str::<serde_yaml::Mapping>(yaml).unwrap();
    let row = row(&entry(
        "{ os: ubuntu-latest, n: 7, flag: false, v: '1.10' }",
    ))
    .unwrap();
    assert_eq!(row["n"], MatrixScalar::Int(7));
    assert_eq!(row["flag"], MatrixScalar::Bool(false));
    assert_eq!(row["v"], MatrixScalar::Text("1.10".into()));
    for refused in [
        "{ v: 3.10 }",
        "{ v: { nested: x } }",
        "{ v: [a] }",
        "{ v: null }",
        "{ stage: a }",
        "{ job_name_suffix: a }",
    ] {
        assert!(super::row(&entry(refused)).is_err(), "{refused}");
    }
}

/// The values GitHub shows: a combination's dimensions in the matrix's order, never what an
/// `include` merged in; an added entry's own keys in its order.
#[test]
fn the_shown_keys_follow_github() {
    let matrix: Value = serde_yaml::from_str(
        "os: [ubuntu-latest]\nbeta: [x]\nalpha: [1]\ninclude:\n  - { os: ubuntu-latest, alpha: 1, extra: e }\n  - { alpha: 5, os: ubuntu-latest }",
    )
    .unwrap();
    let shown: Vec<Vec<String>> = named_entries(&matrix)
        .unwrap()
        .into_iter()
        .map(|(_, keys)| {
            keys.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .collect();
    assert_eq!(shown, [vec!["os", "beta", "alpha"], vec!["alpha", "os"]]);
}

/// A read of another need whose id starts with the job's isn't a read of the job's.
#[test]
fn a_needs_read_matches_the_whole_id() {
    assert!(reads_need("if: needs.test.result == 'success'", "test"));
    assert!(reads_need("${{ needs.test.outputs.v }}", "test"));
    assert!(reads_need("needs.test", "test"));
    assert!(!reads_need(
        "if: needs.test-mypy.result == 'success'",
        "test"
    ));
    assert!(!reads_need("needs.test_two.result", "test"));
    assert!(!reads_need("needs.tests.result", "test"));
    assert!(reads_need(
        "needs.test-mypy.result || needs.test.result",
        "test"
    ));
}

/// Values that differ only in what a job id can't hold give one id, as `orchestrator::dag`
/// names them.
#[test]
fn instance_ids_are_compared_as_generated() {
    let row = |value: &str| {
        BTreeMap::from([
            ("v".to_string(), MatrixScalar::Text(value.into())),
            ("os".to_string(), MatrixScalar::Text("ubuntu-latest".into())),
        ])
    };
    assert_eq!(instance_suffix(&row("3.12")), instance_suffix(&row("3_12")));
    assert_ne!(instance_suffix(&row("3.12")), instance_suffix(&row("3.13")));
}

/// Whitespace inside an expression doesn't hide a read, and any bare `needs` is one.
#[test]
fn a_needs_read_with_whitespace_is_still_a_read() {
    for expression in [
        " toJSON( needs ) ",
        "tojson(needs)",
        " needs . test . result == 'success' ",
        "needs .*.result",
        "needs.* ",
        "contains(needs[ 'test' ].result, 'x')",
        "fromJSON(needs)",
        "needs",
        "format('{0}', needs)",
    ] {
        assert!(
            reads_need(&expression.to_ascii_lowercase(), "test"),
            "{expression}"
        );
    }
    for expression in [
        "needs . test-mypy . result",
        "github.event.needs",
        "steps.needs_check.outputs.x",
        "inputs.needsy",
    ] {
        assert!(!reads_need(expression, "test"), "{expression}");
    }
}

/// Expressions come from each `${{ … }}` and from every `if:`, and nowhere else: a `needs:` key
/// or the word in a script isn't one.
#[test]
fn expressions_are_the_ones_github_evaluates() {
    let value: Value = serde_yaml::from_str(
        "needs: [test]\nif: needs.test.result\nsteps:\n  - run: echo this needs ${{ toJSON( needs ) }} done\n    \
         if: always()\n",
    )
    .unwrap();
    assert_eq!(
        expressions(&value, false),
        vec!["needs.test.result", " toJSON( needs ) ", "always()"]
    );
}

/// A `}}` inside a string literal doesn't close the expression, so the `needs` after it is read.
#[test]
fn a_close_inside_a_literal_is_part_of_the_expression() {
    let value: Value = serde_yaml::from_str(
        "env:\n  R: \"${{ format('{0}}}', needs.test.result) }} ${{ 'it''s' }}\"\n",
    )
    .unwrap();
    assert_eq!(
        expressions(&value, false),
        vec![" format('{0}}}', needs.test.result) ", " 'it''s' "]
    );
}
