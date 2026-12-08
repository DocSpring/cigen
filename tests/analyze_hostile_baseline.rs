//! `cigen analyze` reading a baseline it must refuse (#332's third review): one reached through
//! a `.cigen` linked out of the repository, one over the size limit, and a dangling link at the
//! default path, which must not read as "no baseline".

mod support;

use std::path::Path;

const PLAIN: &str =
    "on: pull_request\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: make\n";

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".github/workflows")).unwrap();
    std::fs::write(dir.path().join(".github/workflows/ci.yml"), PLAIN).unwrap();
    dir
}

/// `cigen analyze` in `root`: whether it succeeded, and its stderr.
fn analyze(root: &Path) -> (bool, String) {
    let output = support::cigen()
        .arg("analyze")
        .arg("--base-dir")
        .arg(root)
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// A baseline outside the repository, reached through a linked `.cigen`, is refused rather than
/// read: it would hide findings with entries the repository doesn't hold.
#[cfg(unix)]
#[test]
fn a_baseline_through_a_linked_directory_is_refused() {
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(
        outside.path().join("analyze-baseline.yml"),
        "accepted: []\n",
    )
    .unwrap();
    let dir = repo();
    std::os::unix::fs::symlink(outside.path(), dir.path().join(".cigen")).unwrap();
    let (ok, stderr) = analyze(dir.path());
    assert!(!ok);
    assert!(stderr.contains("isn't inside the repository"), "{stderr}");
}

#[test]
fn a_baseline_over_the_size_limit_is_refused() {
    let dir = repo();
    std::fs::create_dir_all(dir.path().join(".cigen")).unwrap();
    let big = format!("accepted: []\n# {}\n", "x".repeat(1024 * 1024));
    std::fs::write(dir.path().join(".cigen/analyze-baseline.yml"), big).unwrap();
    let (ok, stderr) = analyze(dir.path());
    assert!(!ok);
    assert!(stderr.contains("over cigen's limit"), "{stderr}");
}

/// A dangling link at the default path is a baseline cigen can't read, not a missing one.
#[cfg(unix)]
#[test]
fn a_dangling_link_at_the_default_path_is_refused() {
    let dir = repo();
    std::fs::create_dir_all(dir.path().join(".cigen")).unwrap();
    std::os::unix::fs::symlink(
        "nowhere.yml",
        dir.path().join(".cigen/analyze-baseline.yml"),
    )
    .unwrap();
    let (ok, stderr) = analyze(dir.path());
    assert!(!ok);
    assert!(stderr.contains("isn't a regular file"), "{stderr}");
}

/// A baseline entry for an unknown rule is named in a warning, with its hidden characters
/// escaped: the committed file can't clear the screen, colour the output or reverse text (#402).
#[test]
fn an_unknown_rules_name_is_escaped_in_the_warning() {
    let dir = repo();
    std::fs::create_dir_all(dir.path().join(".cigen")).unwrap();
    std::fs::write(
        dir.path().join(".cigen/analyze-baseline.yml"),
        "accepted:\n- id: \"\\e[2J\\e[31mEVIL\\u202eTXT:abc\"\n  rule_version: 1\n",
    )
    .unwrap();
    let (ok, stderr) = analyze(dir.path());
    assert!(ok, "{stderr}");
    assert!(
        stderr.contains("entries for `\\u{1b}[2J\\u{1b}[31mEVIL\\u{202e}TXT`"),
        "{stderr}"
    );
    assert!(!stderr.contains(['\u{1b}', '\u{202e}']), "{stderr}");
}

/// A file in the repository hard-linked to one outside it: writing through the link would
/// change the outside file.
#[cfg(unix)]
fn hard_linked(dir: &Path, file: &str, text: &str) -> tempfile::TempDir {
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("other"), text).unwrap();
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    std::fs::hard_link(outside.path().join("other"), &path).unwrap();
    outside
}

/// `--fix-safe` and `--write-baseline` replace the file they change, so a hard link to a file
/// outside the repository leaves that file as it was (#402).
#[cfg(unix)]
#[test]
fn writes_replace_a_hard_link_rather_than_writing_through_it() {
    for (file, text, flag) in [
        (".github/workflows/ci.yml", PLAIN, "--fix-safe"),
        (
            ".cigen/analyze-baseline.yml",
            "accepted: []\n",
            "--write-baseline",
        ),
    ] {
        let dir = repo();
        let outside = hard_linked(dir.path(), file, text);
        let output = support::cigen()
            .arg("analyze")
            .arg("--base-dir")
            .arg(dir.path())
            .arg(flag)
            .output()
            .unwrap();
        assert!(output.status.success(), "{flag}: {output:?}");
        let changed = std::fs::read_to_string(dir.path().join(file)).unwrap();
        assert_ne!(changed, text, "{flag} changed nothing");
        let other = std::fs::read_to_string(outside.path().join("other")).unwrap();
        assert_eq!(other, text, "{flag} wrote through the hard link");
    }
}
