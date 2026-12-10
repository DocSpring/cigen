use super::InputList;

/// A job's definition is part of its hash, so the list form must serialize exactly as the
/// `Vec<String>` it replaced, whichever way it was written.
#[test]
fn without_an_exclude_it_serializes_as_the_old_list() {
    let old = vec!["src/**".to_string(), "@core".to_string()];
    let expected = serde_json::to_string(&old).unwrap();
    for written in ["['src/**', '@core']", "{ include: ['src/**', '@core'] }"] {
        let list: InputList = serde_yaml::from_str(written).unwrap();
        assert_eq!(serde_json::to_string(&list).unwrap(), expected, "{written}");
    }
    let one: InputList = serde_yaml::from_str("'src/**'").unwrap();
    assert_eq!(serde_json::to_string(&one).unwrap(), r#"["src/**"]"#);
    let both: InputList = serde_yaml::from_str("{ include: ['**'], exclude: [d/**] }").unwrap();
    assert_eq!(
        serde_json::to_string(&both).unwrap(),
        r#"{"include":["**"],"exclude":["d/**"]}"#
    );
}
