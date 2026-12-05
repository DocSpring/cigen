//! A git submodule under a job's input glob. `git ls-files` lists it as one entry, its gitlink,
//! and cigen hashes the commit it's pinned to: changing the pin reruns the job, and nothing
//! inside the submodule counts. It hashes the same checked out or not (CI with `submodules:
//! recursive`, or replay's worktrees, which don't check submodules out), or with its directory
//! gone. An input that reaches inside a submodule (`e2e/assets/**/*.c`, `**/*.c`) counts its pin
//! too, since git lists nothing inside it; so does a link to a directory holding one.

mod support;

use support::submodule::{deinit, hash, pin_a_new_commit, with_submodule};

#[test]
fn a_submodule_hashes_by_its_pinned_commit() {
    let (repo, sub) = with_submodule("e2e/**");
    let before = hash(repo.path());

    // A change inside the checked-out submodule that isn't pinned doesn't count.
    std::fs::write(repo.path().join("e2e/assets/a.txt"), "edited").unwrap();
    assert_eq!(hash(repo.path()), before);
    repo.git_output(&["-C", "e2e/assets", "checkout", "--quiet", "--", "a.txt"]);

    // Pinning a new commit reruns the job.
    pin_a_new_commit(&repo, &sub);
    assert_ne!(hash(repo.path()), before);
}

#[test]
fn an_input_inside_a_submodule_counts_its_pin() {
    for input in [
        "e2e/assets/**/*.c",
        "e2e/assets/src/a.c",
        "**/*.c",
        "e2e/other/../assets/src/a.c",
        "e2e//assets/src/a.c",
    ] {
        let (repo, sub) = with_submodule(input);
        let before = hash(repo.path());
        pin_a_new_commit(&repo, &sub);
        assert_ne!(hash(repo.path()), before, "{input}");
    }
}

/// cigen adds `**/package.json` to every job's inputs. A pattern cigen adds never reaches
/// inside a submodule, so a job whose own inputs don't reach it ignores a new pin.
#[test]
fn a_pattern_cigen_adds_doesnt_count_a_submodule() {
    let (repo, sub) = with_submodule("/e2e/t.ts");
    let before = hash(repo.path());
    pin_a_new_commit(&repo, &sub);
    assert_eq!(hash(repo.path()), before);
}

/// `explain` lists a submodule an input reaches by its pin, apart from the files it matches.
#[test]
fn explain_shows_a_submodule_by_its_pin() {
    let (repo, _sub) = with_submodule("e2e/**");
    let pin = repo.git_output(&["rev-parse", "HEAD:e2e/assets"]);
    let output = support::cigen()
        .args(["explain", "e2e"])
        .current_dir(repo.path())
        .output()
        .expect("run cigen explain");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains(&format!("submodule e2e/assets at {}", pin.trim())),
        "{text}"
    );
    assert!(text.contains("e2e/** (1 file, 1 submodule)"), "{text}");
}

#[test]
fn a_submodule_hashes_the_same_checked_out_or_not() {
    let (repo, _sub) = with_submodule("e2e/**");
    let checked_out = hash(repo.path());
    repo.git_output(&["submodule", "deinit", "--quiet", "--force", "e2e/assets"]);
    assert!(repo.path().join("e2e/assets").is_dir());
    assert_eq!(hash(repo.path()), checked_out);

    // Its directory gone altogether, git still knows the pin.
    std::fs::remove_dir(repo.path().join("e2e/assets")).unwrap();
    assert_eq!(hash(repo.path()), checked_out);
}

/// Outside git there's no index to read a pin from: a glob that reaches a submodule
/// `.gitmodules` lists can't be hashed (the tree of a checkout copied without `.git`).
#[test]
fn outside_git_an_input_reaching_a_submodule_fails_to_hash() {
    let (repo, _sub) = with_submodule("e2e/**");
    deinit(&repo);
    let copy = tempfile::tempdir().unwrap();
    copy_without_git(repo.path(), copy.path());
    assert!(copy.path().join(".gitmodules").is_file());
    let output = support::cigen()
        .args(["hash", "--job", "e2e"])
        .current_dir(copy.path())
        // The temporary directory may itself be inside a checkout: git stops looking above it.
        .env("GIT_CEILING_DIRECTORIES", copy.path().parent().unwrap())
        .output()
        .expect("run cigen hash");
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("isn't a git checkout"), "{stderr}");
}

fn copy_without_git(from: &std::path::Path, to: &std::path::Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() == ".git" {
            continue;
        }
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&target).unwrap();
            copy_without_git(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}
