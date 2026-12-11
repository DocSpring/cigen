//! cigen's own CI (`.cigen/`) uses the `rust` module for its Rust jobs. A job that stopped hashing
//! the toolchain file, the lockfile or a crate's manifest would skip after they change, so this
//! checks what `cigen explain` says each skippable job hashes, and that changing a file from each
//! of its input groups changes the job's hash.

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
    for job in ["clippy", "test"] {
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

/// A copy of the repository as a checkout would give it: every file but build output
/// (`target/`, `node_modules/`), git's own directory, cigen's state (`.cigen/cache` and the like)
/// and directory symlinks (the gitignored `docspring/`). Extra files outside the jobs' inputs don't
/// change their hashes, and those inside are the same before and after each change.
fn checkout() -> tempfile::TempDir {
    fn copy_tree(from: &Path, to: &Path) {
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let kind = entry.file_type().unwrap();
            let (source, target) = (entry.path(), to.join(&*name));
            if kind.is_dir() {
                let skip = matches!(&*name, "target" | "node_modules" | ".git")
                    || (from.ends_with(".cigen")
                        && matches!(&*name, "cache" | "skip-cache" | "bin"));
                if !skip {
                    std::fs::create_dir_all(&target).unwrap();
                    copy_tree(&source, &target);
                }
            } else if source.is_file() {
                // A file, or a symlink to one (`AGENTS.md`); a symlink to a directory is skipped.
                std::fs::copy(&source, &target).unwrap();
            }
        }
    }
    let copy = tempfile::tempdir().expect("create temp dir");
    copy_tree(Path::new(env!("CARGO_MANIFEST_DIR")), copy.path());
    copy
}

/// The test job's shards (`matrix: { shard: ... }` in `.cigen/workflows/ci/jobs/test.yml`).
const SHARDS: [&str; 3] = ["1", "2", "3"];

/// Job `job`'s hash in `dir`, with its Rust channel pinned so nothing is fetched: `job` is
/// `name` or `name@shard`, an instance of a sharded job.
fn job_hash(dir: &Path, job: &str) -> String {
    let stable = format!(r#"{{"stable": "{}"}}"#, "a".repeat(64));
    let (job, matrix) = match job.split_once('@') {
        Some((job, shard)) => (
            job,
            vec!["--matrix".to_string(), format!(r#"{{"shard":"{shard}"}}"#)],
        ),
        None => (job, Vec::new()),
    };
    let output = support::cigen()
        .args(["hash", "--job", job, "--rust-channels", &stable])
        .args(&matrix)
        .current_dir(dir)
        .env_remove("GITHUB_OUTPUT")
        .output()
        .expect("run cigen hash");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("UTF-8");
    stdout.lines().last().expect("a hash").trim().to_string()
}

/// One file from each input group of the job, each read by what the job runs: a change to any of
/// them must change the job's hash, or the job would skip with it changed.
#[test]
fn a_change_to_a_file_from_each_input_group_reruns_the_job() {
    let test_files: &[&str] = &[
        "src/main.rs",
        "tests/cli.rs",
        "plugins/provider-circleci/src/shallow_checkout.yml",
        "src/modules/rust/SKILL.md",
        "src/modules/README.md",
        "install.sh",
        "scripts/on-dev",
        // Pins the cargo-nextest the shards run.
        "scripts/tool",
        "scripts/trim-trailing-whitespace.sh",
        "tests/fixtures/rust-dist/manifests.txt",
        "tests/fixtures/node-dist/index.json",
        "tests/fixtures/image-digests.json",
        ".github/workflows/ci.yml",
        "README.md",
        "schemas/v1/cigen.schema.json",
    ];
    let shards = SHARDS.map(|shard| format!("test@{shard}"));
    let mut cases: Vec<(&str, &[&str])> = vec![(
        "clippy",
        &[
            "src/main.rs",
            // `--all-targets` lints the tests, under .clippy.toml.
            "tests/cli.rs",
            ".clippy.toml",
            // Compiled in with `include_str!`.
            "plugins/provider-circleci/src/shallow_checkout.yml",
            "src/modules/rust/SKILL.md",
        ],
    )];
    cases.extend(shards.iter().map(|shard| (shard.as_str(), test_files)));
    let copy = checkout();
    for (job, files) in cases {
        let before = job_hash(copy.path(), job);
        for file in files {
            let path = copy.path().join(file);
            let original = std::fs::read(&path).unwrap_or_else(|error| panic!("{file}: {error}"));
            let mut changed = original.clone();
            changed.extend_from_slice(b"\n");
            std::fs::write(&path, &changed).unwrap();
            let after = job_hash(copy.path(), job);
            std::fs::write(&path, &original).unwrap();
            assert_ne!(before, after, "{job} must rerun when {file} changes");
        }
        assert_eq!(job_hash(copy.path(), job), before, "{job}'s hash is stable");
    }
}

/// Each shard of the test job runs its own third of the tests, so each has its own hash: a pass
/// recorded by one never lets another skip.
#[test]
fn each_test_shard_has_its_own_hash() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let hashes: BTreeSet<String> = SHARDS
        .iter()
        .map(|shard| job_hash(root, &format!("test@{shard}")))
        .collect();
    assert_eq!(hashes.len(), SHARDS.len(), "{hashes:?}");
}

/// Every job of cigen's own CI can skip but the changelog check, which always runs on purpose:
/// CHANGELOG.md's prose names `$GITHUB_PATH`, and a documentation file a script reaches is read
/// whole (#556). A job that stopped skipping (lint did, when the check was one of its steps)
/// shows up as a `never skips` warning.
#[test]
fn every_job_skips_but_the_changelog_check() {
    let copy = checkout();
    let root = copy.path();
    let output = support::cigen()
        .args(["validate"])
        .current_dir(root)
        .output()
        .expect("run cigen validate");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    assert!(!text.contains("never skips"), "{text}");
    let jobs = root.join(".cigen/workflows/ci/jobs");
    let always: Vec<String> = (std::fs::read_dir(&jobs).unwrap())
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            std::fs::read_to_string(path)
                .unwrap()
                .contains("\nalways_run: true")
        })
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(always, ["changelog"]);
}
