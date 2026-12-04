//! cigen's own CI (`.cigen/`) uses the `rust` module for its Rust jobs. A job that stopped hashing
//! the toolchain file, the lockfile or a crate's manifest would skip after they change, so this
//! checks what `cigen explain` says each skippable job hashes.

mod support;

use std::collections::BTreeSet;
use std::path::Path;

/// Every file `cigen explain <job>` lists, from its inputs and derived files.
fn hashed(job: &str) -> BTreeSet<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = support::cigen()
        .args(["explain", job, "--format", "json"])
        .current_dir(root)
        .output()
        .expect("run cigen explain");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let explained: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let mut files = BTreeSet::new();
    collect(&explained["inputs"], &mut files);
    collect(&explained["derived"], &mut files);
    files
}

fn collect(value: &serde_json::Value, files: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::Object(entries) => {
            for (key, value) in entries {
                if key == "path" {
                    files.extend(value.as_str().map(str::to_string));
                } else if key == "files" {
                    for file in value.as_array().into_iter().flatten() {
                        match file.as_str() {
                            Some(file) => {
                                files.insert(file.to_string());
                            }
                            None => collect(file, files),
                        }
                    }
                } else {
                    collect(value, files);
                }
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|item| collect(item, files)),
        _ => {}
    }
}

#[test]
fn the_rust_jobs_hash_the_toolchain_lockfile_and_manifests() {
    for job in ["fmt", "clippy", "test"] {
        let files = hashed(job);
        for file in [
            "rust-toolchain.toml",
            "Cargo.toml",
            "Cargo.lock",
            "crates/mockci/Cargo.toml",
            "plugins/provider-github/Cargo.toml",
            "plugins/provider-circleci/Cargo.toml",
            "build.rs",
            "src/main.rs",
        ] {
            assert!(files.contains(file), "{job} must hash {file}");
        }
    }
    // The tests read the docs' examples, the fixtures and the schemas.
    let test = hashed("test");
    for file in ["README.md", "tests/cli.rs", "schemas/v1/cigen.schema.json"] {
        assert!(test.contains(file), "test must hash {file}");
    }
}
