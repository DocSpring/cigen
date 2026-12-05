use super::*;

#[test]
fn with_and_only_set_bundlers_groups_and_name_them_in_the_key() {
    let dir = project(APP);
    let before = summary(
        &ruby("{ with: [pam, ldap] }", &dir)
            .unwrap()
            .expand("github")
            .unwrap()
            .before,
    );
    assert!(
        before[1].contains("echo 'BUNDLE_WITH=pam:ldap' >> \"$GITHUB_ENV\""),
        "{}",
        before[1]
    );
    assert!(
        before[1].contains(
            "\"BUNDLE_WITHOUT=${BUNDLE_WITHOUT:-} BUNDLE_WITH=pam:ldap BUNDLE_ONLY=${BUNDLE_ONLY:-}\""
        ),
        "{}",
        before[1]
    );

    let before = summary(
        &ruby_on("{ only: [default, test] }", &dir, "cimg/ruby:3.4.1")
            .unwrap()
            .expand("circleci")
            .unwrap()
            .before,
    );
    assert!(
        before[0].contains("echo 'export BUNDLE_ONLY=default:test' >> \"$BASH_ENV\""),
        "{}",
        before[0]
    );
    assert!(
        before[0].contains("BUNDLE_WITH=${BUNDLE_WITH:-} BUNDLE_ONLY=default:test\""),
        "{}",
        before[0]
    );
}

#[test]
fn only_with_with_or_without_is_an_error() {
    let dir = project(APP);
    for params in [
        "{ only: [test], with: [pam] }",
        "{ only: [test], without: [development] }",
    ] {
        let error = error(ruby(params, &dir));
        assert!(error.contains("not both"), "{params}: {error}");
    }
}

#[test]
fn a_group_must_be_one_plain_word() {
    let dir = project(APP);
    for params in [
        "{ with: ['pam ldap'] }",
        "{ only: ['$(id)'] }",
        "{ without: ['a;b'] }",
    ] {
        let error = error(ruby(params, &dir));
        assert!(!error.is_empty(), "{params}");
    }
    assert!(ruby("{ with: [pam_auth], without: [development] }", &dir).is_ok());
}
