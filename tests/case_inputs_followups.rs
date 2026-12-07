//! The #301 case check, after #308's review: `validate`, `generate` and `hash` agree on what a
//! job hashes (escaped globs count), outside git the refusal sees every file hashing reads, a
//! job's refused globs are all named, one input gets one warning per file, and `\!` gets its
//! own error.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

fn config(inputs: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        inputs: {inputs}\n        steps:\n          - run: make test\n"
    )
}

fn write(dir: &Path, path: &str, contents: &str) {
    let full = dir.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, contents).unwrap();
}

fn cigen(dir: &Path, args: &[&str]) -> (bool, String) {
    let output = support::cigen()
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// `d/\[k\].md` hashes `d/[k].md`, so `D/**`, which matches it only ignoring case, misses
/// nothing: validate and generate accept it, as hash does.
#[test]
fn an_escaped_glob_counts_towards_what_the_job_hashes() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(r"['d/\[k\].md', 'D/**']"))
        .write("d/[k].md", "k\n");
    repo.commit("tree");
    for args in [
        &["validate"][..],
        &["generate"][..],
        &["hash", "--job", "test"][..],
    ] {
        let (ok, stderr) = cigen(repo.path(), args);
        assert!(ok, "{args:?}: {stderr}");
    }
}

/// Outside git, hashing reads ignored files too, so the refusal checks them: `build/out.txt`
/// with only an ignored `Build/out.txt` on disk would hash nothing.
#[test]
fn outside_git_an_ignored_file_in_another_case_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "cigen.yml", &config("['build/out.txt']"));
    write(dir.path(), ".gitignore", "Build/\n");
    write(dir.path(), "Build/out.txt", "out\n");
    let (ok, stderr) = cigen(dir.path(), &["validate"]);
    assert!(!ok, "{stderr}");
    assert!(stderr.contains("`Build/out.txt`"), "{stderr}");
}

#[test]
fn every_refused_glob_of_a_job_is_named() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("['README.MD', 'DOCS/**']"))
        .write("README.md", "r\n")
        .write("docs/guide.md", "g\n");
    repo.commit("tree");
    let (ok, stderr) = cigen(repo.path(), &["validate"]);
    assert!(!ok, "{stderr}");
    assert!(stderr.contains("`README.MD` matches no files"), "{stderr}");
    assert!(stderr.contains("`DOCS/**` matches no files"), "{stderr}");
}

/// Tracked `README.md` and `readme.md` with the input `README.md`: the collision warning names
/// both, and no second warning names `readme.md` again.
#[test]
fn files_that_collide_get_one_warning() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("['README.md']"))
        .write("README.md", "upper\n")
        .write("readme.md", "lower\n");
    repo.commit("tree");
    let (ok, stderr) = cigen(repo.path(), &["generate"]);
    assert!(ok, "{stderr}");
    assert_eq!(stderr.matches("warning:").count(), 1, "{stderr}");
    assert!(stderr.contains("differ only in case"), "{stderr}");
}

#[test]
fn an_escaped_bang_says_to_anchor_the_glob() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(r"['\!x.md']"))
        .write("!x.md", "x\n");
    repo.commit("tree");
    let (ok, stderr) = cigen(repo.path(), &["validate"]);
    assert!(!ok, "{stderr}");
    assert!(stderr.contains("escapes `!`"), "{stderr}");
    assert!(stderr.contains("(`/!x.md`)"), "{stderr}");
    assert!(!stderr.contains("separate directories"), "{stderr}");
}
