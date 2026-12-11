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
    repo.write(
        "cigen.yml",
        &config("['README.MD', 'DOCS/**', 'README.MD']"),
    )
    .write("README.md", "r\n")
    .write("docs/guide.md", "g\n");
    repo.commit("tree");
    let (ok, stderr) = cigen(repo.path(), &["validate"]);
    assert!(!ok, "{stderr}");
    // Each refused glob is a problem of its own, and a glob listed twice is named once.
    assert_eq!(
        stderr.matches("`README.MD` matches no files").count(),
        1,
        "{stderr}"
    );
    assert!(stderr.contains("`DOCS/**` matches no files"), "{stderr}");
    assert!(stderr.contains("The config has 2 problems"), "{stderr}");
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

/// Past a glob's start, `!` is ordinary: the advice drops the `\`, and doesn't anchor.
#[test]
fn an_escaped_bang_later_says_it_is_ordinary() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(r"['docs/\!n.md']"))
        .write("docs/!n.md", "n\n");
    repo.commit("tree");
    let (ok, stderr) = cigen(repo.path(), &["validate"]);
    assert!(!ok, "{stderr}");
    assert!(
        stderr.contains("an ordinary character (`docs/!n.md`)"),
        "{stderr}"
    );
    assert!(!stderr.contains("anchor"), "{stderr}");
}

/// In `[...]` a leading `!` negates the class, so `[\!a]` mustn't become `[!a]`.
#[test]
fn an_escaped_bang_in_a_class_says_to_move_it() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(r"['src/[\!a].rs']"))
        .write("src/a.rs", "a\n");
    repo.commit("tree");
    let (ok, stderr) = cigen(repo.path(), &["validate"]);
    assert!(!ok, "{stderr}");
    assert!(stderr.contains("so write `src/[a!].rs`"), "{stderr}");
    assert!(!stderr.contains("`src/[!a].rs`"), "{stderr}");
}

/// 1,000 globs too heavy for one glob set beside the wrong-case `DOCS/guide.md`: the check
/// still refuses it, and with the right case a change to the file moves the hash.
#[test]
fn a_job_with_too_many_globs_for_one_set_is_still_checked() {
    let heavy: Vec<String> = (0..1000)
        .map(|i| {
            format!("'p{i}/**/{{alpha,beta,gamma,delta,epsilon,zeta}}*[!x]*/**/[a-z][a-z]?[0-9]*.{{rs,toml,md,yml,json}}'")
        })
        .collect();
    let inputs = |first: &str| format!("['{first}', {}]", heavy.join(", "));
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(&inputs("DOCS/guide.md")))
        .write("docs/guide.md", "g\n");
    repo.commit("tree");
    let (ok, stderr) = cigen(repo.path(), &["hash", "--job", "test"]);
    assert!(!ok, "{stderr}");
    assert!(
        stderr.contains("`DOCS/guide.md` matches no files"),
        "{stderr}"
    );

    repo.write("cigen.yml", &config(&inputs("docs/guide.md")));
    repo.commit("right case");
    let hash = |repo: &FixtureRepo| {
        let output = support::cigen()
            .args(["hash", "--job", "test"])
            .current_dir(repo.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let before = hash(&repo);
    repo.write("docs/guide.md", "changed\n");
    repo.commit("change");
    assert_ne!(before, hash(&repo));
}

/// A glob too big to match even alone (globset's size limit) can't be checked, so it's an
/// error naming it, never "matches nothing", which would refuse nothing. Its classes are one
/// run, not brace alternatives: a glob with more than 1024 of those is refused before this
/// (`tests/input_braces.rs`).
#[test]
fn a_glob_too_big_to_check_is_an_error() {
    let parts: Vec<String> = (0..12000)
        .map(|i| format!("alpha{i}*[!x]*[a-z]?[0-9]*"))
        .collect();
    let huge = format!("p/**/{}/**", parts.join(""));
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &config(&format!("['docs/guide.md', '{huge}']")),
    )
    .write("docs/guide.md", "g\n");
    repo.commit("tree");
    let (ok, stderr) = cigen(repo.path(), &["validate"]);
    assert!(!ok);
    assert!(
        stderr.contains("is too big for cigen to check"),
        "{}",
        &stderr[..stderr.len().min(300)]
    );
    assert!(stderr.contains("`p/**/alpha0*"));
    // The glob is over 300 KB: the error quotes its start and its length.
    assert!(
        stderr.contains(&format!("…` ({} bytes)", huge.len())),
        "{}",
        &stderr[..stderr.len().min(300)]
    );
    assert!(stderr.len() < 2_000, "{} bytes", stderr.len());
    // `hash` fails before the check, listing the glob, and names it there.
    let (ok, stderr) = cigen(repo.path(), &["hash", "--job", "test"]);
    assert!(!ok);
    assert!(stderr.contains("`p/**/alpha0*"));
}
