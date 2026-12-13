//! A blob committed with CRLF, hashed from the disk under `core.autocrlf=true` (#736).
//! `git hash-object` turns the checked-out CRLF into LF, so on its own it gives the ID of the LF
//! blob another commit stores, though this checkout's bytes differ, and a job that passed there
//! could skip here. `git add` keeps CRLF when the index's blob has it, so a file git sees as
//! unchanged takes the index's ID, and the disk hash matches the trusted one.

mod support;

use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      t:\n        \
                      image: windows-latest\n        inputs: ['src/**']\n        steps:\n          \
                      - run: echo testing\n";

/// The hash job `t` gives itself: with the index trusted (CI's environment for HEAD), or read
/// from the disk.
fn own(repo: &FixtureRepo, trusted: bool) -> String {
    let mut command = support::cigen();
    command
        .current_dir(repo.path())
        .env_remove("GITHUB_OUTPUT")
        .args(["hash", "--job", "t"]);
    if trusted {
        command
            .env("GITHUB_ACTIONS", "true")
            .env("GITHUB_SHA", repo.rev("HEAD"));
    }
    let stdout = command.assert().success().get_output().stdout.clone();
    String::from_utf8(stdout).unwrap().trim().to_string()
}

/// Commits `src/a.txt` as `bytes`, unconverted, then checks it out as a Windows runner does.
fn commit_as_windows(repo: &FixtureRepo, bytes: &str, message: &str) {
    repo.git_output(&["config", "core.autocrlf", "false"]);
    repo.write("src/a.txt", bytes);
    repo.commit(message);
    repo.git_output(&["config", "core.autocrlf", "true"]);
    std::fs::remove_file(repo.path().join("src/a.txt")).unwrap();
    repo.git_output(&["checkout", "--", "src"]);
}

#[test]
fn a_crlf_blob_hashes_from_disk_as_its_own_blob() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG);
    commit_as_windows(&repo, "a\nb\n", "an LF blob");
    let lf = own(&repo, true);
    assert_eq!(own(&repo, false), lf);

    commit_as_windows(&repo, "a\r\nb\n", "a CRLF blob");
    let crlf = own(&repo, true);
    assert_ne!(crlf, lf, "the blobs differ, so the trusted hashes must");
    assert_eq!(
        own(&repo, false),
        crlf,
        "the disk hash took the LF blob's ID"
    );

    // An edit nobody staged still moves the disk hash.
    repo.write("src/a.txt", "a\r\nc\n");
    let edited = own(&repo, false);
    assert_ne!(edited, crlf);
    assert_ne!(edited, lf);
}

/// The stat cache can't hand back an ID from before a commit that left the file's bytes alone:
/// its entries are tied to the file's index entry.
#[test]
fn committing_crlf_without_touching_the_file_moves_the_disk_hash() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG);
    commit_as_windows(&repo, "a\nb\n", "an LF blob");
    let lf = own(&repo, true);

    // Edited to CRLF: `git add` would store the LF blob again, so the hash is the LF one's. The
    // file settles first, or the cache wouldn't keep it (#394).
    repo.write("src/a.txt", "a\r\nb\n");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache.json");
    let cached = |repo: &FixtureRepo| {
        let stdout = support::cigen()
            .current_dir(repo.path())
            .env_remove("GITHUB_OUTPUT")
            .args(["hash", "--job", "t", "--cache"])
            .arg(&cache)
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        String::from_utf8(stdout).unwrap().trim().to_string()
    };
    assert_eq!(cached(&repo), lf);
    assert!(cache.is_file(), "the cache wasn't written");

    repo.git_output(&[
        "-c",
        "core.autocrlf=false",
        "commit",
        "-q",
        "-am",
        "a CRLF blob",
    ]);
    let crlf = own(&repo, true);
    assert_ne!(crlf, lf);
    assert_eq!(cached(&repo), crlf);
}
