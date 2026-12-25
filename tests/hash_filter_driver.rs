//! STATUS known problem 54: a filter driver decides the bytes a checkout writes for the files
//! it filters. When its command runs a file in the repository (`sh tools/smudge.sh`), that
//! file is hashed with the driver's config, so an edit to it moves the hash of every file the
//! filter covers. A path the driver names that git doesn't track gets a value used once, so
//! the job runs. `lfs.fetchinclude` and `lfs.fetchexclude`, which decide whether Git LFS writes
//! a pointer or the content, are hashed with the `lfs` driver.

mod support;

use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      t:\n        \
                      image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
                      - run: cat src/a.txt\n";

fn run(repo: &FixtureRepo, ci: bool) -> String {
    let mut command = support::cigen();
    command
        .current_dir(repo.path())
        .args(["hash", "--job", "t", "--base-dir", "."]);
    if ci {
        command
            .env("GITHUB_ACTIONS", "true")
            .env("GITHUB_SHA", repo.rev("HEAD"));
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// A repository whose `*.txt` files go through filter `x`, with `smudge` as its smudge command
/// and `tools/smudge.sh` tracked.
fn repo(smudge: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.git_output(&["config", "filter.x.clean", "cat"]);
    repo.git_output(&["config", "filter.x.smudge", smudge]);
    repo.write("cigen.yml", CONFIG)
        .write(".gitattributes", "*.txt filter=x\n")
        .write("tools/smudge.sh", "cat\n")
        .write("src/a.txt", "aaaa\n");
    repo.commit("A");
    repo
}

/// Editing the script the smudge command runs moves the hash, on a laptop and in CI.
#[test]
fn editing_the_script_a_filter_runs_moves_the_hash() {
    let repo = repo("sh tools/smudge.sh");
    let before = (run(&repo, false), run(&repo, true));
    assert_eq!(before.0, before.1);
    repo.write("tools/smudge.sh", "tr a-z A-Z\n");
    repo.commit("B");
    assert_ne!(before.0, run(&repo, false));
    assert_ne!(before.1, run(&repo, true));
}

/// A program spelled `./tools/smudge.sh` is the same file.
#[test]
fn a_dot_slash_spelling_names_the_same_script() {
    let repo = repo("./tools/smudge.sh");
    let before = run(&repo, true);
    repo.write("tools/smudge.sh", "tr a-z A-Z\n");
    repo.commit("B");
    assert_ne!(before, run(&repo, true));
}

/// A path the driver names that git doesn't track can't be hashed: each hash is used once.
#[test]
fn an_untracked_script_makes_each_hash_used_once() {
    let repo = repo("sh tools/missing.sh");
    assert_ne!(run(&repo, true), run(&repo, true));
}

/// A driver that runs only programs from the image hashes the same each time.
#[test]
fn a_driver_of_plain_programs_hashes_alike() {
    let repo = repo("tr A-Z a-z");
    assert_eq!(run(&repo, true), run(&repo, true));
}

/// `lfs.fetchinclude` decides whether an LFS file checks out as a pointer or its content.
#[test]
fn lfs_fetch_settings_move_an_lfs_files_hash() {
    let repo = FixtureRepo::new();
    repo.git_output(&["config", "filter.lfs.clean", "cat"]);
    repo.git_output(&["config", "filter.lfs.smudge", "cat"]);
    repo.write("cigen.yml", CONFIG)
        .write(".gitattributes", "*.txt filter=lfs\n")
        .write("src/a.txt", "aaaa\n");
    repo.commit("A");
    let before = run(&repo, true);
    repo.git_output(&["config", "lfs.fetchinclude", "docs/**"]);
    let included = run(&repo, true);
    assert_ne!(before, included);
    repo.git_output(&["config", "lfs.fetchexclude", "src/**"]);
    assert_ne!(included, run(&repo, true));
}

/// A file the driver's script sources is followed too: editing it moves the hash.
#[test]
fn editing_a_file_the_script_sources_moves_the_hash() {
    let repo = repo("sh tools/smudge.sh");
    repo.write("tools/smudge.sh", "#!/bin/sh\n. tools/lib.sh\ncat\n")
        .write("tools/lib.sh", "true\n");
    repo.commit("B");
    let before = run(&repo, true);
    repo.write("tools/lib.sh", "false\n");
    repo.commit("C");
    assert_ne!(before, run(&repo, true));
}

/// A script the grammar doesn't read (an expansion) makes each hash used once.
#[test]
fn a_script_outside_the_grammar_makes_each_hash_used_once() {
    let repo = repo("sh tools/smudge.sh");
    repo.write("tools/smudge.sh", ". \"$HOME/lib.sh\"\ncat\n");
    repo.commit("B");
    assert_ne!(run(&repo, true), run(&repo, true));
}

/// A driver no file uses doesn't make the hash used once, however it reads.
#[test]
fn an_unused_unreadable_driver_changes_nothing() {
    let repo = repo("tr A-Z a-z");
    repo.git_output(&["config", "filter.other.smudge", "sh $X"]);
    assert_eq!(run(&repo, true), run(&repo, true));
}

/// A script that changes directory, or sets a variable before a command, is outside the
/// grammar: each hash is used once.
#[test]
fn a_move_or_an_assignment_makes_each_hash_used_once() {
    for script in ["cd tools\nsh smudge-lib.sh\n", "PATH=tools mytool\n"] {
        let repo = repo("sh tools/smudge.sh");
        repo.write("tools/smudge.sh", script);
        repo.commit("B");
        assert_ne!(run(&repo, true), run(&repo, true), "{script}");
    }
}

/// Past 32 files behind one driver cigen stops following, and the hash is used once rather than
/// leaving the rest out.
#[test]
fn too_many_files_make_each_hash_used_once() {
    let chain = |count: usize| {
        let repo = repo("sh tools/s0.sh");
        for n in 0..count {
            let next = if n + 1 < count {
                format!("sh tools/s{}.sh\n", n + 1)
            } else {
                "cat\n".to_string()
            };
            repo.write(&format!("tools/s{n}.sh"), &next);
        }
        repo.commit("B");
        repo
    };
    let within = chain(32);
    assert_eq!(run(&within, true), run(&within, true));
    let past = chain(33);
    assert_ne!(run(&past, true), run(&past, true));
}
