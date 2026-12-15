use super::*;
use std::fs;

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (file, text) in files {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

fn msrv(path: &str, files: &[(&str, &str)]) -> Result<Msrv> {
    let dir = project(files);
    read(path, dir.path())
}

#[test]
fn a_crate_s_own_rust_version_is_read() {
    let found = msrv(
        ".",
        &[(
            "Cargo.toml",
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\nrust-version = \"1.75\"\n",
        )],
    )
    .unwrap();
    assert_eq!(
        found,
        Msrv {
            version: "1.75".to_string(),
            file: "Cargo.toml".to_string()
        }
    );
}

#[test]
fn a_crate_that_inherits_it_reads_the_workspace_s_own_value() {
    let workspace =
        "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.package]\nrust-version = \"1.80.1\"\n";
    let member = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nrust-version.workspace = true\n";
    let found = msrv(
        "crates/app",
        &[("Cargo.toml", workspace), ("crates/app/Cargo.toml", member)],
    )
    .unwrap();
    assert_eq!(found.version, "1.80.1");
    assert_eq!(found.file, "Cargo.toml");
    // The inline table spelling is the same key.
    let member =
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nrust-version = { workspace = true }\n";
    let found = msrv(
        "crates/app",
        &[("Cargo.toml", workspace), ("crates/app/Cargo.toml", member)],
    )
    .unwrap();
    assert_eq!(found.version, "1.80.1");
    // A virtual manifest at `path` has the value itself.
    assert_eq!(
        msrv(".", &[("Cargo.toml", workspace)]).unwrap().version,
        "1.80.1"
    );
}

#[test]
fn a_missing_rust_version_is_an_error_naming_the_file() {
    let error = msrv(
        ".",
        &[(
            "Cargo.toml",
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\n",
        )],
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("`Cargo.toml`, which has none"), "{error}");
    assert!(error.contains("rust-version = \"1.75\""), "{error}");
    // Inherited from a workspace that doesn't set it: the workspace's file is named.
    let error = msrv(
        "crates/app",
        &[
            ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
            (
                "crates/app/Cargo.toml",
                "[package]\nname = \"app\"\nrust-version.workspace = true\n",
            ),
        ],
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("`Cargo.toml`, which has none"), "{error}");
    // Inherited with no workspace above.
    let error = msrv(
        "crates/app",
        &[(
            "crates/app/Cargo.toml",
            "[package]\nname = \"app\"\nrust-version.workspace = true\n",
        )],
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("no `Cargo.toml` above it"), "{error}");
}

#[test]
fn only_a_plain_version_is_taken() {
    for version in ["1.75", "1.75.0"] {
        let text = format!("[package]\nname = \"a\"\nrust-version = \"{version}\"\n");
        assert_eq!(
            msrv(".", &[("Cargo.toml", &text)]).unwrap().version,
            version
        );
    }
    for version in [
        "\"1\"",
        "\"stable\"",
        "\"1.75; rm -rf ~\"",
        "\"1.75.0-beta\"",
        "\"$(id)\"",
        "175",
    ] {
        let text = format!("[package]\nname = \"a\"\nrust-version = {version}\n");
        let error = msrv(".", &[("Cargo.toml", &text)]).unwrap_err().to_string();
        assert!(error.contains("isn't a Rust version"), "{version}: {error}");
    }
}

#[test]
fn a_root_package_reads_its_own_workspace_package() {
    // One `Cargo.toml` that's both the workspace and its root package, as loco-rs writes it.
    let manifest = "[workspace]\nmembers = [\"xtask\"]\n\n[workspace.package]\nrust-version = \"1.94\"\n\n[package]\nname = \"app\"\nversion = \"0.1.0\"\nrust-version.workspace = true\n";
    let found = msrv(".", &[("Cargo.toml", manifest)]).unwrap();
    assert_eq!(found.version, "1.94");
    assert_eq!(found.file, "Cargo.toml");
    // A member below it still finds the root, above its own manifest.
    let member =
        "[package]\nname = \"xtask\"\nversion = \"0.1.0\"\nrust-version.workspace = true\n";
    let found = msrv(
        "xtask",
        &[("Cargo.toml", manifest), ("xtask/Cargo.toml", member)],
    )
    .unwrap();
    assert_eq!(found.version, "1.94");
}

#[test]
fn package_workspace_names_the_root_past_a_nearer_one() {
    let outer =
        "[workspace]\nmembers = [\"tools/app\"]\n\n[workspace.package]\nrust-version = \"1.70\"\n";
    let nearer = "[workspace]\nmembers = []\n\n[workspace.package]\nrust-version = \"1.90\"\n";
    let member = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nworkspace = \"../..\"\nrust-version.workspace = true\n";
    let files = [
        ("Cargo.toml", outer),
        ("tools/Cargo.toml", nearer),
        ("tools/app/Cargo.toml", member),
    ];
    let found = msrv("tools/app", &files).unwrap();
    assert_eq!(found.version, "1.70");
    assert_eq!(found.file, "Cargo.toml");
}

#[test]
fn package_workspace_outside_the_project_or_without_a_workspace_is_refused() {
    let member = |to: &str| {
        format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nworkspace = \"{to}\"\nrust-version.workspace = true\n"
        )
    };
    let outside = msrv("app", &[("app/Cargo.toml", &member("../.."))]).unwrap_err();
    assert!(
        format!("{outside:#}").contains("outside the project"),
        "{outside:#}"
    );
    let plain = "[package]\nname = \"other\"\nversion = \"0.1.0\"\n";
    let missing = msrv(
        "app",
        &[
            ("app/Cargo.toml", &member("../other")),
            ("other/Cargo.toml", plain),
        ],
    )
    .unwrap_err();
    assert!(
        format!("{missing:#}").contains("isn't a `Cargo.toml` with a `[workspace]`"),
        "{missing:#}"
    );
}
