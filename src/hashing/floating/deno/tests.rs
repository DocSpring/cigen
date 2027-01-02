use super::*;

#[test]
fn lines_float_and_releases_dont() {
    assert_eq!(parse("2").unwrap(), Some(vec![2]));
    assert_eq!(parse("2.x").unwrap(), Some(vec![2]));
    assert_eq!(parse("v2.x").unwrap(), Some(vec![2]));
    assert_eq!(parse("v2").unwrap(), Some(vec![2]));
    assert_eq!(parse("2.1").unwrap(), Some(vec![2, 1]));
    assert_eq!(parse("2.1.x").unwrap(), Some(vec![2, 1]));
    assert_eq!(parse(" v2.1.x ").unwrap(), Some(vec![2, 1]));
    assert_eq!(parse("2.1.4").unwrap(), None);
    assert_eq!(parse("v2.1.4").unwrap(), None);
}

#[test]
fn channels_commits_ranges_and_prereleases_are_refused() {
    for spec in [
        "",
        "canary",
        "rc",
        "lts",
        "latest",
        "stable",
        "0123456789abcdef0123456789abcdef01234567",
        "^2.1",
        "~2.1",
        ">=2",
        "2 || 3",
        "2.0.0-rc.1",
        "2.1.4.x",
        "2.1.4.5",
        "2..1",
        "vv2",
        "2.X",
        "2.*",
    ] {
        let error = parse(spec).unwrap_err().to_string();
        assert!(error.contains("Deno"), "{spec}: {error}");
    }
}

#[test]
fn prereleases_and_other_names_in_the_list_are_not_releases() {
    assert_eq!(release("v2.1.4"), Some([2, 1, 4]));
    assert_eq!(release("v2.0.0-rc.10"), None);
    assert_eq!(release("v2.0.0+build"), None);
    assert_eq!(release("2.1.4"), None);
    assert_eq!(release("v2.1"), None);
    assert_eq!(display(&[2, 1, 4]), "2.1.4");
}

#[test]
fn the_newest_stable_release_a_line_takes_in_and_no_older_one() {
    let text = r#"{"cli": ["v3.0.0-rc.1", "v2.9.10", "v2.9.9", "v2.1.5", "v2.1.4", "v2.0.0-rc.10", "v1.46.3"]}"#;
    let list = releases(text).unwrap();
    assert_eq!(list.len(), 5);
    assert_eq!(newest(&list, &[2]), Some(&[2, 9, 10]));
    assert_eq!(newest(&list, &[2, 1]), Some(&[2, 1, 5]));
    assert_eq!(newest(&list, &[1]), Some(&[1, 46, 3]));
    // Only a prerelease of 3 is listed, and nothing of 2.2: no match, rather than an older line.
    assert_eq!(newest(&list, &[3]), None);
    assert_eq!(newest(&list, &[2, 2]), None);
}

#[test]
fn a_list_that_isnt_the_json_expected_is_an_error() {
    assert!(releases(r#"["v2.1.4"]"#).is_err());
    assert!(releases(r#"{"cli": "v2.1.4"}"#).is_err());
    assert_eq!(
        releases(r#"{"cli": ["canary"]}"#).unwrap(),
        Vec::<Release>::new()
    );
}

#[test]
fn an_exact_release_resolves_to_itself_without_the_v() {
    let resolution = resolve("v2.1.4", &Source::Live);
    assert_eq!(resolution.value, "2.1.4");
    assert_eq!(resolution.release.as_deref(), Some("2.1.4"));
}
