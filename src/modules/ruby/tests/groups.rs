use super::*;
use crate::modules::Context;
use std::fs;
use tempfile::TempDir;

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
        before[1].contains("echo 'BUNDLE_WITH=pam:ldap'"),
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

#[test]
fn the_resolved_parameters_name_every_group_setting() {
    let dir = project(APP);
    let resolved = ruby("{ with: [pam], without: [development] }", &dir)
        .unwrap()
        .resolved();
    assert_eq!(resolved["with"], serde_json::json!(["pam"]));
    assert_eq!(resolved["without"], serde_json::json!(["development"]));
    let resolved = ruby("{ only: [default, test] }", &dir).unwrap().resolved();
    assert_eq!(resolved["only"], serde_json::json!(["default", "test"]));
}

/// What the key's groups command prints in `dir`, with `BUNDLE_APP_CONFIG` set or not.
fn key_groups(params: &str, dir: &TempDir, app_config: Option<&str>) -> String {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    let context = Context {
        root: dir.path(),
        image: "",
        job: "test",
        hashed: false,
        env: Vec::new(),
        default_branch: "main",
    };
    let ruby = load_ruby(&params, &context).unwrap();
    let mut command = std::process::Command::new("sh");
    command
        .arg("-c")
        .arg(ruby.groups())
        .current_dir(dir.path())
        .env_remove("BUNDLE_WITHOUT")
        .env_remove("BUNDLE_WITH")
        .env_remove("BUNDLE_ONLY")
        .env_remove("BUNDLE_APP_CONFIG");
    if let Some(app_config) = app_config {
        command.env("BUNDLE_APP_CONFIG", app_config);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn bundlers_local_config_changes_the_key() {
    // Bundler reads `.bundle/config` before the environment, so a group setting there changes
    // what's installed even when the module sets `without:`.
    let dir = project(APP);
    let plain = key_groups("{ without: [development] }", &dir, None);
    fs::create_dir_all(dir.path().join(".bundle")).unwrap();
    fs::write(
        dir.path().join(".bundle/config"),
        "---\nBUNDLE_WITHOUT: \"test\"\n",
    )
    .unwrap();
    let configured = key_groups("{ without: [development] }", &dir, None);
    assert_ne!(plain, configured);
    assert!(
        configured.contains("BUNDLE_WITHOUT: \"test\""),
        "{configured}"
    );

    // `BUNDLE_APP_CONFIG` moves it, relative to the app's root.
    fs::create_dir_all(dir.path().join("conf")).unwrap();
    fs::write(dir.path().join("conf/config"), "---\nBUNDLE_ONLY: \"x\"\n").unwrap();
    let moved = key_groups("{ without: [development] }", &dir, Some("conf"));
    assert!(moved.contains("BUNDLE_ONLY: \"x\""), "{moved}");
    assert!(!moved.contains("BUNDLE_WITHOUT: \"test\""), "{moved}");
}

#[test]
fn the_local_config_is_read_from_path() {
    let dir = project(&[
        ("app/Gemfile", "source 'https://rubygems.org'\n"),
        ("app/Gemfile.lock", "GEM\n"),
        ("app/.ruby-version", "3.4.1\n"),
        ("app/.bundle/config", "---\nBUNDLE_WITH: \"pam\"\n"),
        (".bundle/config", "---\nBUNDLE_WITH: \"root\"\n"),
    ]);
    let groups = key_groups("{ path: app }", &dir, None);
    assert!(groups.contains("BUNDLE_WITH: \"pam\""), "{groups}");
    assert!(!groups.contains("root"), "{groups}");
}
