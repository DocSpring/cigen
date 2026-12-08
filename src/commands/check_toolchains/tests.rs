use super::{CheckToolchainsArgs, check_toolchains_command, installed_checksum};
use std::fs;

fn home(files: &[(&str, &str)]) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join("update-hashes")).unwrap();
    for (name, contents) in files {
        fs::write(home.path().join("update-hashes").join(name), contents).unwrap();
    }
    home
}

#[test]
fn one_toolchain_of_the_channel_needs_no_host() {
    let home = home(&[
        ("stable-x86_64-unknown-linux-gnu", "5B7037AED7436905B9C8"),
        ("1.99.1-x86_64-unknown-linux-gnu", "fb152be80975c194aa5f"),
    ]);
    let checksum = installed_checksum(home.path(), "stable", || panic!("no host needed")).unwrap();
    assert_eq!(checksum, "5b7037aed7436905b9c8");
}

#[test]
fn several_toolchains_of_the_channel_take_the_hosts() {
    let home = home(&[
        ("stable-x86_64-unknown-linux-gnu", "aaaaaaaaaaaaaaaaaaaa"),
        ("stable-aarch64-unknown-linux-gnu", "bbbbbbbbbbbbbbbbbbbb"),
    ]);
    let checksum = installed_checksum(home.path(), "stable", || {
        Some("aarch64-unknown-linux-gnu".to_string())
    })
    .unwrap();
    assert_eq!(checksum, "bbbbbbbbbbbbbbbbbbbb");
    let error = installed_checksum(home.path(), "stable", || None).unwrap_err();
    assert!(
        format!("{error:#}").contains("no default host"),
        "{error:#}"
    );
}

#[test]
fn a_version_channel_doesnt_take_a_longer_version() {
    let home = home(&[("1.80.1-x86_64-unknown-linux-gnu", "aaaaaaaaaaaaaaaaaaaa")]);
    assert!(installed_checksum(home.path(), "1.80", || None).is_err());
}

#[test]
fn no_file_or_no_checksum_cant_be_checked() {
    let empty = tempfile::tempdir().unwrap();
    assert!(installed_checksum(empty.path(), "stable", || None).is_err());
    let home = home(&[("stable-x86_64-unknown-linux-gnu", "not a checksum")]);
    assert!(installed_checksum(home.path(), "stable", || None).is_err());
}

#[test]
fn a_toolchain_that_names_its_host_reads_that_hosts_file() {
    let home = home(&[
        ("stable-x86_64-unknown-linux-gnu", "aaaaaaaaaaaaaaaaaaaa"),
        ("stable-aarch64-apple-darwin", "bbbbbbbbbbbbbbbbbbbb"),
    ]);
    let checksum = installed_checksum(home.path(), "stable-aarch64-apple-darwin", || {
        panic!("the toolchain names its host")
    })
    .unwrap();
    assert_eq!(checksum, "bbbbbbbbbbbbbbbbbbbb");
}

#[test]
fn a_missing_or_unreadable_toolchains_file_fails_the_check() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cigen-toolchains.json");
    let check = |hash: &str| {
        super::check_toolchains_command(super::CheckToolchainsArgs {
            file: file.clone(),
            hash: hash.to_string(),
        })
        .unwrap()
    };
    assert!(!check("abc"), "a missing file must fail closed");
    fs::write(&file, "not json").unwrap();
    assert!(!check("abc"), "an unreadable file must fail closed");
    fs::write(&file, "{}").unwrap();
    assert!(
        !check("abc"),
        "a file a step overwrote with `{{}}` must fail closed"
    );
    fs::write(&file, r#"{"hash":"abc","toolchains":{}}"#).unwrap();
    assert!(check("abc"), "a job that hashed no channel may record");
    assert!(!check("def"), "another hash's record must fail closed");
    assert!(!check(""), "no hash to compare must fail closed");
}

/// An action ref that moved after the plan keeps the job from recording, Rust channels or not;
/// a file written before this field (no `actions_moved`) still reads.
#[test]
fn a_moved_action_ref_fails_the_check() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("toolchains.json");
    let check = |json: &str| {
        fs::write(&file, json).unwrap();
        check_toolchains_command(CheckToolchainsArgs {
            file: file.clone(),
            hash: "abc".to_string(),
        })
        .unwrap()
    };
    assert!(check(r#"{"hash":"abc","toolchains":{}}"#));
    assert!(check(
        r#"{"hash":"abc","toolchains":{},"actions_moved":[]}"#
    ));
    assert!(!check(
        r#"{"hash":"abc","toolchains":{},"actions_moved":["action `a/b@v1` moved"]}"#
    ));
}
