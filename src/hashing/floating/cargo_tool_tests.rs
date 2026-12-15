use super::*;

#[test]
fn a_tool_is_read_with_its_version() {
    assert_eq!(
        parse("cargo-hack").unwrap(),
        Tool {
            name: "cargo-hack",
            version: Version::Newest
        }
    );
    assert_eq!(
        parse("cargo-deny@0.18").unwrap().version,
        Version::Line(vec![0, 18])
    );
    assert_eq!(parse("just@1").unwrap().version, Version::Line(vec![1]));
    assert_eq!(
        parse("cargo-nextest@0.9.100").unwrap().version,
        Version::Exact("0.9.100".to_string())
    );
    assert_eq!(
        parse("wasm-bindgen-cli@0.3.0-rc.1").unwrap().version,
        Version::Exact("0.3.0-rc.1".to_string())
    );
}

#[test]
fn anything_else_is_refused() {
    for spec in [
        "",
        "@1.0.0",
        "Cargo-Hack",
        "-x",
        "cargo hack",
        "cargo-hack,cargo-deny",
        "cargo-hack@",
        "cargo-hack@latest",
        "cargo-hack@^0.6",
        "cargo-hack@0.6.x",
        "cargo-hack@0.6-rc.1",
        "cargo-hack@1.2.3.4",
        "cargo-hack@1.2.3-",
        "cargo-hack@1.2.3-$X",
        "cargo-hack@99999999999999999999999",
        "../cargo-hack",
    ] {
        assert!(parse(spec).is_err(), "{spec} was read");
    }
}

#[test]
fn only_stable_releases_count() {
    assert_eq!(release("0.6.48"), Some([0, 6, 48]));
    assert_eq!(release("1.0.0-rc.1"), None);
    assert_eq!(release("0.6"), None);
    assert_eq!(release("latest"), None);
}

#[test]
fn a_crate_s_index_path_follows_its_name_s_length() {
    assert_eq!(index_path("a"), "1/a");
    assert_eq!(index_path("ab"), "2/ab");
    assert_eq!(index_path("syn"), "3/s/syn");
    assert_eq!(index_path("cargo-hack"), "ca/rg/cargo-hack");
}
