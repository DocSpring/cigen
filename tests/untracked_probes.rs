//! Fast defaults, PR 2: a module or a step that asks "which file exists" answers as CI's checkout
//! would (`cigen::tree`). An ignored file (a local `Cargo.lock`, a contributor's `.node-version`,
//! build output a step names) changes neither what's picked nor the hash, as it changes neither
//! on CI's clean checkout. An untracked file git doesn't ignore counts as the disk has it: it's
//! about to be committed, or the project has no first commit yet.

mod support;

use support::fixture_repo::FixtureRepo;

/// A repository with `files` committed and `.gitignore` ignoring `ignored`, whose one job uses
/// `job` (the YAML of `.cigen/workflows/ci/jobs/test.yml`).
fn repo(job: &str, files: &[(&str, &str)], ignored: &[&str]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", job)
        .write(".gitignore", &format!("{}\n", ignored.join("\n")));
    for (path, contents) in files {
        repo.write(path, contents);
    }
    repo.commit("initial");
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Writes the untracked `path` and asserts the hash didn't move.
fn untracked_changes_nothing(repo: &FixtureRepo, path: &str, contents: &str) {
    let before = hash(repo);
    repo.write(path, contents);
    assert!(
        repo.git_output(&["ls-files", "--", path]).is_empty(),
        "`{path}` is untracked"
    );
    assert_eq!(before, hash(repo), "an untracked `{path}` changed the hash");
}

const RUST_JOB: &str = "modules:\n  - rust\ninputs: \"src/**\"\nsteps:\n  - run: cargo test\n";

const RUST_FILES: &[(&str, &str)] = &[
    (
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    ),
    ("rust-toolchain.toml", "[toolchain]\nchannel = \"1.80.1\"\n"),
    ("src/lib.rs", "pub fn one() -> u8 { 1 }\n"),
];

/// From tools: the rust module picks `Cargo.lock` as its lockfile when one is on disk, and
/// hashes the pick (`resolved()`), so a lockfile `.gitignore` keeps out of git still counts.
#[test]
fn an_ignored_cargo_lock_isnt_the_rust_modules_lockfile() {
    let repo = repo(RUST_JOB, RUST_FILES, &["Cargo.lock"]);
    untracked_changes_nothing(&repo, "Cargo.lock", "version = 4\n");
}

/// A legacy `rust-toolchain` file nobody committed beside the tracked `rust-toolchain.toml`.
#[test]
fn an_untracked_rust_toolchain_file_isnt_read() {
    let repo = repo(RUST_JOB, RUST_FILES, &["rust-toolchain"]);
    untracked_changes_nothing(&repo, "rust-toolchain", "1.79.0\n");
}

const NODE_JOB: &str = "modules:\n  - node\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      \
     command: npm test\n";

const NODE_FILES: &[(&str, &str)] = &[
    (
        "package.json",
        "{\"packageManager\": \"npm@10.9.0\", \"scripts\": {\"test\": \"echo ok\"}}\n",
    ),
    ("package-lock.json", "{}\n"),
    (".nvmrc", "22\n"),
    ("src/index.js", "export const one = 1;\n"),
];

/// A contributor's `.node-version`, ignored, beside the committed `.nvmrc`.
#[test]
fn an_ignored_node_version_file_isnt_read() {
    let repo = repo(NODE_JOB, NODE_FILES, &[".node-version"]);
    untracked_changes_nothing(&repo, ".node-version", "20\n");
}

/// A stray `pnpm-lock.yaml` (someone ran pnpm once) beside the committed `package-lock.json`.
#[test]
fn an_untracked_lockfile_doesnt_pick_the_package_manager() {
    let repo = repo(NODE_JOB, NODE_FILES, &["pnpm-lock.yaml"]);
    untracked_changes_nothing(&repo, "pnpm-lock.yaml", "lockfileVersion: '9.0'\n");
}

/// An ignored `.ruby-version` beside the committed `.tool-versions`.
#[test]
fn an_ignored_ruby_version_isnt_read() {
    let job = "modules:\n  - ruby\ninputs: \"lib/**\"\nsteps:\n  - run: bundle exec rake\n";
    let files = [
        ("Gemfile", "source 'https://rubygems.org'\n"),
        ("Gemfile.lock", "GEM\n"),
        (".tool-versions", "ruby 3.4.1\n"),
        ("lib/app.rb", "module App; end\n"),
    ];
    let repo = repo(job, &files, &[".ruby-version"]);
    untracked_changes_nothing(&repo, ".ruby-version", "3.3.0\n");
}

/// Build output a step names (`cat build/out.txt`) isn't an input: CI's checkout never has it.
#[test]
fn an_ignored_file_a_step_names_isnt_an_input() {
    let job = "inputs: \"src/**\"\nsteps:\n  - run: make && cat build/out.txt\n";
    let files = [("src/main.c", "int main(void) { return 0; }\n")];
    let repo = repo(job, &files, &["build/"]);
    untracked_changes_nothing(&repo, "build/out.txt", "one\n");
    let before = hash(&repo);
    repo.write("build/out.txt", "two\n");
    assert_eq!(
        before,
        hash(&repo),
        "an edit to the ignored file changed the hash"
    );
}

/// The same step naming a file that's untracked but not ignored: it's about to be committed, so
/// it's an input, and editing it moves the hash.
#[test]
fn an_untracked_file_git_doesnt_ignore_is_an_input() {
    let job = "inputs: \"src/**\"\nsteps:\n  - run: make && cat notes/out.txt\n";
    let files = [("src/main.c", "int main(void) { return 0; }\n")];
    let repo = repo(job, &files, &["build/"]);
    repo.write("notes/out.txt", "one\n");
    assert!(repo.git_output(&["ls-files", "--", "notes"]).is_empty());
    let before = hash(&repo);
    repo.write("notes/out.txt", "two\n");
    assert_ne!(
        before,
        hash(&repo),
        "an edit to the untracked, unignored file didn't move the hash"
    );
}

/// Untracked files under a directory git has no tracked file in, ignored by a pattern on the
/// files rather than the directory (`build/*`, `*.txt`): still ignored, so an edit moves
/// nothing. A negated pattern's file isn't ignored, so an edit to it does (review M2).
#[test]
fn files_ignored_by_a_pattern_in_an_untracked_directory_dont_count() {
    for ignore in ["build/*", "*.txt\n!keep.txt"] {
        let job = "inputs: \"src/**\"\nsteps:\n  - run: make && cat build/out.txt build/keep.txt\n";
        let files = [("src/main.c", "int main(void) { return 0; }\n")];
        let repo = repo(job, &files, &[ignore]);
        repo.write("build/out.txt", "one\n")
            .write("build/keep.txt", "one\n");
        let before = hash(&repo);
        repo.write("build/out.txt", "two\n");
        let after = hash(&repo);
        if ignore == "build/*" {
            assert_eq!(before, after, "{ignore}: an ignored file moved the hash");
            continue;
        }
        assert_eq!(before, after, "{ignore}: an ignored file moved the hash");
        repo.write("build/keep.txt", "two\n");
        assert_ne!(
            after,
            hash(&repo),
            "{ignore}: a negated, untracked file is an input"
        );
    }
}

/// A nested repository the outer one doesn't track as a submodule (a stray `git init`, an
/// upstream cloned over a vendored copy) never answers for files the outer one tracks: an edit
/// to one moves the hash even when the nested repository ignores it (review M1).
#[test]
fn a_nested_repository_never_hides_a_file_the_outer_one_tracks() {
    let job = "inputs: \"src/**\"\nsteps:\n  - run: make && node vendor/act/dist/index.js\n";
    let files = [
        ("src/main.c", "int main(void) { return 0; }\n"),
        ("vendor/act/dist/index.js", "console.log(1)\n"),
    ];
    let repo = repo(job, &files, &[]);
    let nested = repo.path().join("vendor/act");
    let init = cigen::git::command(&nested)
        .args(["init", "-q", "."])
        .status()
        .unwrap();
    assert!(init.success());
    repo.write("vendor/act/.gitignore", "dist/\n");
    let before = hash(&repo);
    repo.write("vendor/act/dist/index.js", "console.log(2)\n");
    assert_ne!(
        before,
        hash(&repo),
        "an edit to a tracked file must move the hash"
    );
}

/// Inside a snapshot and outside one, the tree gives the same answer for every path.
#[test]
fn the_tree_answers_the_same_in_a_snapshot_and_out() {
    let repo = repo(
        "steps:\n  - run: true\n",
        &[("src/main.c", "x\n")],
        &["build/*", "*.log", "!keep.log"],
    );
    repo.write("build/out.txt", "x\n")
        .write("keep.log", "x\n")
        .write("debug.log", "x\n")
        .write("notes/todo.txt", "x\n");
    let nested = repo.path().join("stray");
    std::fs::create_dir_all(&nested).unwrap();
    assert!(
        cigen::git::command(&nested)
            .args(["init", "-q", "."])
            .status()
            .unwrap()
            .success()
    );
    repo.write("stray/inner.txt", "x\n");
    let paths = [
        "src/main.c",
        "src",
        "build",
        "build/out.txt",
        "keep.log",
        "debug.log",
        "notes",
        "notes/todo.txt",
        "stray",
        "stray/inner.txt",
        "nothing",
        "src/../src/main.c",
    ];
    let outside: Vec<_> = paths
        .iter()
        .map(|path| cigen::tree::entry(repo.path(), std::path::Path::new(path)).unwrap())
        .collect();
    let _snapshot = cigen::pathspec::Snapshot::begin();
    for (path, expected) in paths.iter().zip(outside) {
        let inside = cigen::tree::entry(repo.path(), std::path::Path::new(path)).unwrap();
        assert_eq!(inside, expected, "{path}");
    }
}

/// In a local action's directory, an ignored file (a `debug.log`) isn't there, so it neither
/// moves the hash nor makes it a value used once (review S3); a tracked file deleted from disk
/// but not yet staged is left out, as elsewhere, rather than failing the hash (review S2).
#[test]
fn a_local_actions_ignored_and_deleted_files() {
    let job = "inputs: \"src/**\"\nsteps:\n  - uses: ./.github/actions/setup\n  - run: make\n";
    let files = [
        ("src/main.c", "int main(void) { return 0; }\n"),
        (
            ".github/actions/setup/action.yml",
            "name: s\nruns:\n  using: composite\n  steps:\n    - run: bash \"$GITHUB_ACTION_PATH/helper.sh\"\n      shell: bash\n",
        ),
        (".github/actions/setup/helper.sh", "echo hi\n"),
        (".github/actions/setup/other.sh", "echo other\n"),
    ];
    let repo = repo(job, &files, &["*.log"]);
    let before = hash(&repo);
    assert_eq!(before, hash(&repo), "the hash is stable");
    repo.write(".github/actions/setup/debug.log", "x\n");
    assert_eq!(
        before,
        hash(&repo),
        "an ignored file in the action's directory changed the hash"
    );
    std::fs::remove_file(repo.path().join(".github/actions/setup/other.sh")).unwrap();
    let deleted = hash(&repo);
    assert_ne!(before, deleted, "a deleted file moves the hash");
    assert_eq!(
        deleted,
        hash(&repo),
        "and the hash is stable, not a value used once"
    );
}
