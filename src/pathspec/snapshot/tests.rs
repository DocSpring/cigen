use crate::hashing::{FileHasher, PipelineValues, hash_job};
use std::path::Path;

/// A git project whose matrix job `test` needs `build`, with inputs, a group with an exclude,
/// a module's derived patterns, and a pattern that matches nothing (so the case check lists
/// every file).
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("integration_tests/module_ruby");
    for file in ["Gemfile", "Gemfile.lock", ".ruby-version"] {
        std::fs::copy(fixture.join(file), root.join(file)).unwrap();
    }
    for (path, text) in [
        ("src/lib.rs", "lib"),
        ("src/gen/out.rs", "generated"),
        ("lib/a.rb", "a"),
    ] {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), text).unwrap();
    }
    std::fs::write(
        root.join("cigen.yml"),
        "provider: github
input_groups:
  sources: { include: ['src/**'], exclude: ['src/gen/**'] }
workflows:
  ci:
    jobs:
      build:
        modules: [ruby]
        inputs: ['@sources', 'lib/**']
        steps:
          - run: bundle exec rake
      test:
        needs: [build]
        inputs: ['@sources', 'nothing/**']
        matrix:
          toolchain: [stable, beta, nightly]
        steps:
          - run: cargo +${{ matrix.toolchain }} test
",
    )
    .unwrap();
    for args in [&["init", "-q"][..], &["add", "-A"]] {
        let status = crate::git::command(root).args(args).status().unwrap();
        assert!(status.success());
    }
    dir
}

fn hash(root: &Path, files: &mut FileHasher, entry: &str) -> String {
    let config = crate::config::load_for(&root.join("cigen.yml"), root).unwrap();
    hash_job(
        &config,
        "test",
        root,
        files,
        None,
        None,
        Some(entry),
        &PipelineValues::default(),
    )
    .unwrap()
    .hash
}

/// Replay hashes every instance inside one snapshot per commit (#360): each instance's hash is
/// the one it gets alone, as `cigen hash --matrix` computes it, and git is read for the first
/// instance only.
#[test]
fn instances_in_a_snapshot_hash_as_they_do_alone_and_read_git_once() {
    let dir = project();
    let root = dir.path();
    let entries = ["stable", "beta", "nightly"].map(|t| format!(r#"{{"toolchain":"{t}"}}"#));
    let alone: Vec<String> = entries
        .iter()
        .map(|entry| hash(root, &mut FileHasher::new(None), entry))
        .collect();
    let before = crate::pathspec::git_reads();
    let hashes: Vec<String> = {
        let _snapshot = super::Snapshot::begin();
        let mut files = FileHasher::new(None);
        let first = hash(root, &mut files, &entries[0]);
        let once = crate::pathspec::git_reads();
        assert!(once > before);
        let mut hashes = vec![first];
        for entry in &entries[1..] {
            // A fresh FileHasher, so only the snapshot can save a read.
            hashes.push(hash(root, &mut FileHasher::new(None), entry));
        }
        assert_eq!(
            crate::pathspec::git_reads(),
            once,
            "git read again for a later instance"
        );
        hashes
    };
    assert_eq!(hashes, alone);
    // Each instance hashes its own entry.
    assert_ne!(hashes[0], hashes[1]);
    assert_ne!(hashes[1], hashes[2]);
    // Closed, the snapshot reads git again.
    let after = crate::pathspec::git_reads();
    hash(root, &mut FileHasher::new(None), &entries[0]);
    assert!(crate::pathspec::git_reads() > after);
}

/// A snapshot opened inside another keeps the outer one's listings when it closes.
#[test]
fn an_inner_snapshot_leaves_the_outer_one_open() {
    let dir = project();
    let root = dir.path();
    let _outer = super::Snapshot::begin();
    crate::pathspec::list_files(root, "src/**").unwrap();
    drop(super::Snapshot::begin());
    let reads = crate::pathspec::git_reads();
    crate::pathspec::list_files(root, "src/**").unwrap();
    assert_eq!(crate::pathspec::git_reads(), reads);
}

/// Every listing a snapshot reuses, as `(name, debug text)`: globs read each way, an exclude,
/// the submodule pins and the case check's verdicts.
fn listings(root: &Path) -> Vec<(String, String)> {
    use crate::pathspec::{CaseCheck, list_derived, list_files, list_inputs, submodule_pins};
    let mut found = Vec::new();
    for pattern in [
        "src/**",
        "**/*.rs",
        "vendor/lib/**",
        "Gemfile.lock",
        "nothing/**",
    ] {
        found.push((
            format!("inputs {pattern}"),
            format!("{:?}", list_inputs(root, pattern)),
        ));
        found.push((
            format!("derived {pattern}"),
            format!("{:?}", list_derived(root, pattern)),
        ));
        found.push((
            format!("files {pattern}"),
            format!("{:?}", list_files(root, pattern)),
        ));
    }
    found.push(("pins".into(), format!("{:?}", submodule_pins(root))));
    let case = CaseCheck::new(root).unwrap();
    for patterns in [
        &["SRC/lib.rs"][..],
        &["src/LIB.rs", "src/**"],
        &["lib/A.rb"],
    ] {
        found.push((
            format!("case {patterns:?}"),
            format!("{:?}", case.check(patterns).map_err(|e| format!("{e:#}"))),
        ));
    }
    found
}

/// Read through a snapshot, first and reused, every listing is what git gives without one:
/// globs, excludes, pins (a submodule's gitlink in the fixture) and case checks.
#[test]
fn a_snapshot_lists_exactly_what_git_does() {
    let dir = project();
    let root = dir.path();
    let pin = "1234567890123456789012345678901234567890";
    let status = crate::git::command(root)
        .args(["update-index", "--add", "--cacheinfo"])
        .arg(format!("160000,{pin},vendor/lib"))
        .status()
        .unwrap();
    assert!(status.success());
    let uncached = listings(root);
    assert!(
        uncached.iter().any(|(_, text)| text.contains(pin)),
        "{uncached:?}"
    );
    let _snapshot = super::Snapshot::begin();
    assert_eq!(listings(root), uncached, "read into the snapshot");
    let reads = crate::pathspec::git_reads();
    assert_eq!(listings(root), uncached, "reused from the snapshot");
    assert_eq!(crate::pathspec::git_reads(), reads);
}

/// Without a snapshot (generate, `cigen hash`, the planner) nothing is remembered: a file the
/// work tree adds, staged but not committed, is listed and hashed at once.
#[test]
fn without_a_snapshot_every_listing_reads_git() {
    let dir = project();
    let root = dir.path();
    let entry = r#"{"toolchain":"stable"}"#;
    let before = hash(root, &mut FileHasher::new(None), entry);
    assert!(
        !crate::pathspec::list_files(root, "src/**")
            .unwrap()
            .iter()
            .any(|path| path.ends_with("added.rs"))
    );
    std::fs::write(root.join("src/added.rs"), "added").unwrap();
    let status = crate::git::command(root)
        .args(["add", "src/added.rs"])
        .status()
        .unwrap();
    assert!(status.success());
    assert!(
        crate::pathspec::list_files(root, "src/**")
            .unwrap()
            .iter()
            .any(|path| path.ends_with("added.rs"))
    );
    assert_ne!(hash(root, &mut FileHasher::new(None), entry), before);
}

/// Inside a snapshot, loading the config (`relist`) and hashing (`current`) check case against
/// one listing, so they can't disagree; outside one, each load lists afresh.
#[test]
fn the_case_check_is_the_snapshots_while_it_lives() {
    use crate::pathspec::CaseCheck;
    use std::sync::Arc;
    let dir = project();
    let root = dir.path();
    {
        let _snapshot = super::Snapshot::begin();
        let loaded = CaseCheck::relist(root).unwrap();
        assert!(Arc::ptr_eq(&loaded, &CaseCheck::current(root).unwrap()));
        assert!(Arc::ptr_eq(&loaded, &CaseCheck::shared(root).unwrap()));
    }
    let first = CaseCheck::relist(root).unwrap();
    assert!(!Arc::ptr_eq(&first, &CaseCheck::relist(root).unwrap()));
    assert!(!Arc::ptr_eq(&first, &CaseCheck::current(root).unwrap()));
}

/// Each snapshot lists the files for its own case check: one opened after another closes
/// lists again, since the files may have changed between them (replay checks out the next
/// commit), while loading and hashing inside one share a single check.
#[test]
fn each_snapshot_has_its_own_case_check() {
    use crate::pathspec::CaseCheck;
    use std::sync::Arc;
    let dir = project();
    let root = dir.path();
    let first = {
        let _snapshot = super::Snapshot::begin();
        let loaded = CaseCheck::relist(root).unwrap();
        assert!(Arc::ptr_eq(&loaded, &CaseCheck::current(root).unwrap()));
        loaded
    };
    let _snapshot = super::Snapshot::begin();
    let second = CaseCheck::relist(root).unwrap();
    assert!(
        !Arc::ptr_eq(&first, &second),
        "a later snapshot reused an earlier one's case check"
    );
}

#[test]
fn another_modules_memo_lives_only_as_long_as_the_snapshot() {
    let count = |add: usize| {
        super::memo("test", |n: &mut usize| {
            *n += add;
            *n
        })
    };
    assert_eq!(count(1), None, "kept outside a snapshot");
    {
        let _snapshot = super::Snapshot::begin();
        assert_eq!(count(1), Some(1));
        assert_eq!(count(1), Some(2));
    }
    let _snapshot = super::Snapshot::begin();
    assert_eq!(count(1), Some(1), "kept after its snapshot ended");
}
