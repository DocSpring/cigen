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
