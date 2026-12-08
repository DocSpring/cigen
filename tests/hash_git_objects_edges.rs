//! Ways a file's checkout bytes change while its object ID doesn't, or a name `git hash-object`
//! reads as another file's. Each must move the hash (#412's review).

mod support;

use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      t:\n        \
                      image: ubuntu-latest\n        inputs: ['src/**', '?b?']\n        steps:\n          \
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

fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG).write("src/a.txt", "aaaa\n");
    repo.commit("A");
    repo
}

fn checkout_again(repo: &FixtureRepo, path: &str) {
    std::fs::remove_file(repo.path().join(path)).unwrap();
    repo.git_output(&["checkout", "--", path]);
}

/// The legacy `crlf` attribute still decides the checkout's eol (convert.c reads it when `text`
/// is unspecified). With core.autocrlf=true, `*.txt -crlf` turns CRLF into LF on checkout.
#[test]
fn a_legacy_crlf_attribute_moves_the_ci_hash() {
    let repo = repo();
    repo.git_output(&["config", "core.autocrlf", "true"]);
    checkout_again(&repo, "src/a.txt");
    let before_bytes = std::fs::read(repo.path().join("src/a.txt")).unwrap();
    let before = run(&repo, true);
    // Committed alone, as the author's machine would (a `git add -A` here would re-add the
    // CRLF working copy as a CRLF blob under `-crlf`).
    repo.write(".gitattributes", "*.txt -crlf\n");
    repo.git_output(&["add", ".gitattributes"]);
    repo.git_output(&["commit", "-q", "-m", "attrs"]);
    checkout_again(&repo, "src/a.txt");
    assert_ne!(
        before_bytes,
        std::fs::read(repo.path().join("src/a.txt")).unwrap()
    );
    assert_ne!(before, run(&repo, true));
}

/// `git status` decides by stat data; with core.trustctime=false or core.checkStat=minimal a
/// same-size edit that puts the mtime back is invisible to it, and the index's ID is stale. The
/// checkout guard runs status with git's defaults.
#[cfg(unix)]
#[test]
fn a_stat_invisible_edit_moves_the_ci_hash() {
    stat_invisible_edit_moves_the_ci_hash("core.trustctime", "false");
}

#[cfg(unix)]
#[test]
fn a_stat_invisible_edit_moves_the_ci_hash_with_minimal_stat_checks() {
    stat_invisible_edit_moves_the_ci_hash("core.checkStat", "minimal");
}

#[cfg(unix)]
fn stat_invisible_edit_moves_the_ci_hash(key: &str, value: &str) {
    let repo = repo();
    repo.git_output(&["config", key, value]);
    std::thread::sleep(std::time::Duration::from_millis(1200));
    repo.git_output(&["update-index", "--really-refresh"]);
    let before = run(&repo, true);
    let path = repo.path().join("src/a.txt");
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::fs::write(&path, "bbbb\n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert_eq!(
        repo.git_output(&["status", "--porcelain", "--untracked-files=no"]),
        ""
    );
    assert_ne!(before, run(&repo, true));
}

/// `git hash-object --stdin-paths` C-unquotes a line starting with `"`: a file named `"b"` is
/// hashed as `b`.
#[cfg(unix)]
#[test]
fn editing_a_file_named_with_a_leading_quote_moves_the_hash() {
    let repo = repo();
    repo.write("b", "one\n").write("\"b\"", "q1\n");
    repo.commit("q");
    let before = run(&repo, false);
    repo.write("\"b\"", "q2\n");
    assert_ne!(before, run(&repo, false));
}

/// `--stdin-paths` drops a trailing CR from each line: `src/c\r` is hashed as `src/c`.
#[cfg(unix)]
#[test]
fn editing_a_file_whose_name_ends_in_cr_moves_the_hash() {
    let repo = repo();
    repo.write("src/c\r", "x\n").write("src/c", "y\n");
    repo.commit("c");
    let before = run(&repo, false);
    repo.write("src/c\r", "z\n");
    assert_ne!(before, run(&repo, false));
}
