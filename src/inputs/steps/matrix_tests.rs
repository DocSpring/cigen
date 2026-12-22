use super::{instances, values};
use std::collections::{BTreeMap, BTreeSet};

fn of(yaml: &str) -> BTreeMap<String, BTreeSet<String>> {
    let block: serde_yaml::Mapping = serde_yaml::from_str(yaml).unwrap();
    values(Some(&block))
}

fn keys(yaml: &str) -> Vec<String> {
    of(yaml).into_keys().collect()
}

#[test]
fn only_keys_whose_every_value_is_a_known_plain_word_have_values() {
    assert_eq!(
        keys("strategy: {matrix: {target: [x86_64, aarch64], n: [1, 2], flag: [true]}}"),
        ["flag", "n", "target"]
    );
    assert!(keys("strategy: {matrix: {target: [x86_64, 'a; cd ..']}}").is_empty());
    // A quote would close the quotes around `pytest -m "${{ matrix.markers }}"` (#870).
    assert!(keys("strategy: {matrix: {markers: [slow, 'x\" -p y']}}").is_empty());
    assert_eq!(
        keys("strategy: {matrix: {target: [x], other: ['$(x)']}}"),
        ["target"]
    );
    assert!(
        keys("strategy: {matrix: {target: [x], include: [{target: 'y z'}]}}").is_empty(),
        "an include entry's value counts"
    );
    // A key only an include entry sets may or may not be set: it's read with each value
    // and empty (#606).
    assert_eq!(
        keys("strategy: {matrix: {target: [x], include: [{extra: y}]}}"),
        ["extra", "target"]
    );
    assert!(
        keys("strategy: {matrix: {include: [{extra: y}, {extra: '$(x)'}]}}").is_empty(),
        "an include-only key with a value that isn't plain"
    );
    assert!(keys("strategy: {matrix: '${{ fromJSON(inputs.m) }}'}").is_empty());
    assert!(keys("strategy: {matrix: {target: '${{ fromJSON(inputs.t) }}'}}").is_empty());
    assert!(keys("strategy: {matrix: {target: [x], include: '${{ x }}'}}").is_empty());
    assert!(keys("strategy: {matrix: {target: [['nested']]}}").is_empty());
}

#[test]
fn an_include_entry_adds_its_value_to_a_listed_key() {
    let values = of("strategy: {matrix: {os: [linux], include: [{os: windows}]}}");
    assert_eq!(
        values["os"],
        BTreeSet::from(["linux".into(), "windows".into()])
    );
}

/// #606: GitHub's `include:` entries alone, each its own combination. A key some combination
/// may not set is read empty too, which is what GitHub puts in.
#[test]
fn a_key_only_include_sets_is_read_with_each_value_and_empty_where_unset() {
    let set = |values: &[&str]| -> BTreeSet<String> {
        values.iter().map(|value| value.to_string()).collect()
    };
    let values = of(
        "strategy: {matrix: {include: [{name: plain, args: ''}, {name: custom, args: --custom}]}}",
    );
    assert_eq!(values["args"], set(&["", "--custom"]));
    assert_eq!(values["name"], set(&["plain", "custom"]));
    // An entry that leaves the key out.
    let values = of("strategy: {matrix: {include: [{name: a, args: --x}, {name: b}]}}");
    assert_eq!(values["args"], set(&["", "--x"]));
    // Listed keys: a combination the include entry doesn't extend lacks its key.
    let values = of("strategy: {matrix: {os: [linux], include: [{extra: y}]}}");
    assert_eq!(values["extra"], set(&["", "y"]));
    // An entry that sets another listed key may make a combination of its own, without `os`.
    let values = of("strategy: {matrix: {os: [linux], n: [1], include: [{n: 2}]}}");
    assert_eq!(values["os"], set(&["", "linux"]));
    let values = of("strategy: {matrix: {os: [linux], include: [{os: mac}]}}");
    assert_eq!(values["os"], set(&["linux", "mac"]));
    let mut texts = instances("scripts/test.sh ${{ matrix.args }}", &values_of_args()).unwrap();
    texts.sort();
    assert_eq!(texts, ["scripts/test.sh ", "scripts/test.sh --custom"]);
}

fn values_of_args() -> BTreeMap<String, BTreeSet<String>> {
    of("strategy: {matrix: {include: [{args: ''}, {args: --custom}]}}")
}

#[test]
fn a_text_is_read_once_per_combination_of_the_keys_it_names() {
    let values = of("strategy: {matrix: {a: [x, y], b: [1, 2], c: [z]}}");
    let mut texts = instances("sh t/${{ matrix.a }}/${{matrix.b}}.sh", &values).unwrap();
    texts.sort();
    assert_eq!(
        texts,
        ["sh t/x/1.sh", "sh t/x/2.sh", "sh t/y/1.sh", "sh t/y/2.sh"]
    );
    assert_eq!(instances("sh t/x.sh", &values), None);
    assert_eq!(instances("sh ${{ matrix.unknown }}", &values), None);
}

#[test]
fn too_many_combinations_leave_the_expression() {
    let list: Vec<String> = (0..9).map(|n| n.to_string()).collect();
    let yaml = format!(
        "strategy: {{matrix: {{a: [{0}], b: [{0}]}}}}",
        list.join(", ")
    );
    let values = of(&yaml);
    assert_eq!(instances("${{ matrix.a }}${{ matrix.b }}", &values), None);
    assert_eq!(instances("${{ matrix.a }}", &values).unwrap().len(), 9);
}
