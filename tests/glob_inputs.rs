//! What an input glob matches, by gitignore's rules: a glob with no `/` matches at any depth, a
//! leading `/` anchors it to the root, `*` stays within one directory, `**/` matches zero or more
//! directories, and a directory matches every file under it. The same inside a git repository
//! (where only tracked files count) and outside one. A glob that matches too little is a false
//! skip, so each case changes a file the glob must match and asserts the job's hash changes.

mod support;

use sha2::{Digest, Sha256};
use std::path::Path;
use support::fixture_repo::FixtureRepo;

fn config(inputs: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      check:\n        image: ubuntu-latest\n        inputs: {inputs}\n        steps:\n          - run: make check\n"
    )
}

fn hash(dir: &Path) -> String {
    let output = support::cigen()
        .args(["hash", "--job", "check"])
        .current_dir(dir)
        .output()
        .expect("run cigen hash");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn write(dir: &Path, path: &str, contents: &str) {
    let full = dir.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, contents).unwrap();
}

/// A tree with Markdown at the root, in `docs/` and in `docs/guide/`.
fn tree(dir: &Path, inputs: &str) {
    write(dir, "cigen.yml", &config(inputs));
    write(dir, "README.md", "readme");
    write(dir, "docs/a.md", "a");
    write(dir, "docs/guide/b.md", "b");
    write(dir, "src/lib.rs", "lib");
}

/// Whether changing `path` changes the hash, in a git repository with every file tracked.
fn changes_hash_in_git(inputs: &str, path: &str) -> bool {
    let repo = FixtureRepo::new();
    tree(repo.path(), inputs);
    repo.commit("tree");
    let before = hash(repo.path());
    write(repo.path(), path, "changed");
    repo.commit("change");
    before != hash(repo.path())
}

/// The same, in a directory that isn't a git repository.
fn changes_hash_outside_git(inputs: &str, path: &str) -> bool {
    let dir = tempfile::tempdir().unwrap();
    tree(dir.path(), inputs);
    let before = hash(dir.path());
    write(dir.path(), path, "changed");
    before != hash(dir.path())
}

fn changes_hash(inputs: &str, path: &str) -> bool {
    let in_git = changes_hash_in_git(inputs, path);
    let outside = changes_hash_outside_git(inputs, path);
    assert_eq!(
        in_git, outside,
        "`{inputs}` and {path}: git and the fallback disagree"
    );
    in_git
}

#[test]
fn a_double_star_matches_files_at_the_root() {
    assert!(changes_hash("['**/*.md']", "README.md"));
    assert!(changes_hash("['**/*.md']", "docs/guide/b.md"));
}

#[test]
fn a_double_star_matches_files_directly_in_its_directory() {
    assert!(changes_hash("['docs/**/*.md']", "docs/a.md"));
    assert!(changes_hash("['docs/**/*.md']", "docs/guide/b.md"));
    assert!(!changes_hash("['docs/**/*.md']", "README.md"));
}

#[test]
fn a_glob_without_a_slash_matches_at_any_depth() {
    assert!(changes_hash("['*.md']", "README.md"));
    assert!(changes_hash("['*.md']", "docs/a.md"));
    assert!(changes_hash("['*.md']", "docs/guide/b.md"));
    assert!(changes_hash("['lib.rs']", "src/lib.rs"));
    assert!(!changes_hash("['*.md']", "src/lib.rs"));
}

#[test]
fn a_leading_slash_anchors_a_glob_to_the_root() {
    assert!(changes_hash("['/*.md']", "README.md"));
    assert!(!changes_hash("['/*.md']", "docs/a.md"));
    assert!(changes_hash("['./*.md']", "README.md"));
    assert!(!changes_hash("['./*.md']", "docs/a.md"));
}

#[test]
fn a_single_star_after_a_slash_stays_in_one_directory() {
    assert!(changes_hash("['docs/*.md']", "docs/a.md"));
    assert!(!changes_hash("['docs/*.md']", "docs/guide/b.md"));
    assert!(!changes_hash("['docs/*.md']", "README.md"));
}

#[test]
fn a_directory_matches_every_file_under_it() {
    assert!(changes_hash("['docs']", "docs/guide/b.md"));
    assert!(changes_hash("['docs/**']", "docs/guide/b.md"));
    assert!(changes_hash("['guide']", "docs/guide/b.md"));
    assert!(!changes_hash("['/guide']", "docs/guide/b.md"));
    assert!(!changes_hash("['docs']", "src/lib.rs"));
}

#[test]
fn hash_patterns_match_like_inputs() {
    // `cigen hash --pattern` uses the same matching as a job's inputs.
    let repo = FixtureRepo::new();
    tree(repo.path(), "['src/**']");
    repo.commit("tree");
    let pattern = |dir: &Path| {
        let output = support::cigen()
            .args(["hash", "--pattern", "**/*.md"])
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    let before = pattern(repo.path());
    write(repo.path(), "README.md", "changed");
    repo.commit("change");
    assert_ne!(before, pattern(repo.path()));
}

/// A file's path goes into the hash as git writes it, with `/`, whichever way it was listed:
/// on Windows, a directory walk gives `docs\guide\b.md`. So the same tree lists the same files
/// in a git repository and outside one, on every OS (the `windows-latest` CI job runs this). The
/// hashes themselves differ: in git a file hashes by its object ID, outside it by its bytes.
#[test]
fn the_same_tree_lists_the_same_in_git_and_outside_it() {
    let explain = |dir: &Path| -> String {
        let output = support::cigen()
            .args(["explain", "check"])
            .current_dir(dir)
            .output()
            .expect("run cigen explain");
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .filter(|line| !line.starts_with("Hash:"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    for inputs in ["'docs/**'", "'*.md'", "docs/guide"] {
        let repo = FixtureRepo::new();
        tree(repo.path(), inputs);
        repo.commit("tree");
        let dir = tempfile::tempdir().unwrap();
        tree(dir.path(), inputs);
        let listed = explain(dir.path());
        assert!(listed.contains("docs/guide/b.md"), "{inputs}: {listed}");
        assert_eq!(explain(repo.path()), listed, "{inputs}");
    }
    // `cigen hash --pattern` outside git: its digest names each file with `/`.
    let dir = tempfile::tempdir().unwrap();
    tree(dir.path(), "'docs/**'");
    let output = support::cigen()
        .args(["hash", "--pattern", "docs/**"])
        .current_dir(dir.path())
        .output()
        .expect("run cigen hash --pattern");
    assert!(output.status.success(), "{output:?}");
    let mut expected = Sha256::new();
    expected.update(format!("hash-format {}\0", cigen::hashing::HASH_FORMAT).as_bytes());
    for (path, contents) in [("docs/a.md", "a"), ("docs/guide/b.md", "b")] {
        let mut file = Sha256::new();
        file.update(b"bytes\0");
        file.update(Sha256::digest(contents.as_bytes()));
        expected.update(path.as_bytes());
        expected.update([0u8]);
        expected.update(file.finalize());
    }
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        hex::encode(expected.finalize())
    );
}

/// A Windows path in `inputs` (`docs\guide`, `src\*.rs`) would be a glob that matches nothing,
/// since `\` escapes the next character, so editing the files it means would never rerun the
/// job. It's an error instead, in a git repository and outside one, and so is
/// `cigen hash --pattern` with one.
#[test]
fn a_backslash_separator_in_inputs_is_an_error() {
    for inputs in [
        r"'docs\guide'",
        r"'docs\**'",
        r"'docs/guide\b.md'",
        r"'src\*.rs'",
        r"'docs\\guide'",
        r"'docs\{guide}'",
        r"'docs\[guide]'",
    ] {
        let repo = FixtureRepo::new();
        tree(repo.path(), inputs);
        repo.commit("tree");
        let dir = tempfile::tempdir().unwrap();
        tree(dir.path(), inputs);
        for root in [repo.path(), dir.path()] {
            for args in [&["hash", "--job", "check"][..], &["validate"][..]] {
                let output = support::cigen()
                    .args(args)
                    .current_dir(root)
                    .output()
                    .unwrap();
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(!output.status.success(), "{inputs} {args:?}: {stderr}");
                assert!(
                    stderr.contains("separate directories with `/`"),
                    "{inputs} {args:?}: {stderr}"
                );
            }
        }
    }
    let output = support::cigen()
        .args(["hash", "--pattern", r"src\*.rs"])
        .current_dir(tempfile::tempdir().unwrap().path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
}

/// A real escape still works: `docs/\[x\].md` names the file `docs/[x].md`.
#[test]
fn an_escaped_glob_character_still_matches_its_file() {
    let inputs = r"'docs/\[x\].md'";
    let check = |changes: bool, label: &str| assert!(changes, "{label}");
    let in_git = {
        let repo = FixtureRepo::new();
        tree(repo.path(), inputs);
        write(repo.path(), "docs/[x].md", "x");
        repo.commit("tree");
        let before = hash(repo.path());
        write(repo.path(), "docs/[x].md", "changed");
        repo.commit("change");
        before != hash(repo.path())
    };
    check(in_git, "in git");
    let dir = tempfile::tempdir().unwrap();
    tree(dir.path(), inputs);
    write(dir.path(), "docs/[x].md", "x");
    let before = hash(dir.path());
    write(dir.path(), "docs/[x].md", "changed");
    check(before != hash(dir.path()), "outside git");
}

/// A brace group stands for each of its alternatives, an empty one included, the same in git
/// and on disk (#687).
#[test]
fn a_brace_group_matches_each_alternative() {
    assert!(changes_hash("['docs/{x,guide}/*.md']", "docs/guide/b.md"));
    assert!(!changes_hash("['docs/{x,guide}/*.md']", "docs/a.md"));
    // An empty alternative: `{,.}README.md` is `README.md` and `.README.md`, at any depth.
    assert!(changes_hash("['{,.}README.md']", "README.md"));
    assert!(changes_hash("['{,.}README.md']", "docs/.README.md"));
    // An empty directory leaves `docs//a.md`, which is `docs/a.md`.
    assert!(changes_hash("['docs/{,guide}/a.md']", "docs/a.md"));
}
