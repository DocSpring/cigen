//! #692: a trusted step under its own `working-directory` that names `.` (`pip install -e .`
//! run by a program cigen can't read) hashes that directory, `<dir>/**`, never the whole
//! repository. The root, where the job starts, isn't where the step is.

mod support;

use support::fixture_repo::FixtureRepo;

/// The job `test` with one trusted step running `script` in `dir`, then one that reads `src`.
fn config(dir: &str, script: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n          - run: {script:?}\n            working-directory: {dir}\n            \
         trust_inputs: installs the package\n          - run: cat src/lib.rs\n"
    )
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// Whether editing each of `files` in turn moves the job's hash, for the step running `script`
/// in `dir`.
fn moves(dir: &str, script: &str, files: &[&str]) -> Vec<bool> {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config(dir, script))
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("README.md", "docs\n")
        .write("pkg/setup.py", "print(1)\n")
        .write("pkg/mod/a.py", "A = 1\n")
        .write("lib/b.py", "B = 1\n");
    repo.commit("initial");
    let mut out = Vec::new();
    for file in files {
        let before = hash(&repo);
        repo.write(file, "changed\n");
        repo.commit("edit");
        out.push(before != hash(&repo));
    }
    out
}

const PIP: &str = "\"$RUNNER_TEMP/venv/bin/pip\" install -e .";

#[test]
fn a_trusted_step_naming_dot_in_its_working_directory_hashes_only_that_directory() {
    for script in [
        PIP,
        "\"$RUNNER_TEMP/venv/bin/pip\" install -e ./",
        "\"$X\" \"$PWD\"",
    ] {
        assert_eq!(
            moves("pkg", script, &["README.md", "lib/b.py"]),
            [false, false],
            "{script}: a file outside pkg moved the hash"
        );
        assert_eq!(
            moves("pkg", script, &["pkg/setup.py", "pkg/mod/a.py"]),
            [true, true],
            "false skip: {script}: a file inside pkg left the hash"
        );
    }
}

#[test]
fn such_a_step_at_the_root_or_that_may_move_hashes_every_directory_it_may_be_in() {
    // No `working-directory`: `.` is the root, so every file counts.
    assert_eq!(
        moves(".", PIP, &["README.md", "pkg/setup.py"]),
        [true, true]
    );
    // A step that may move before its refused command (a `cd`, or an `eval` that may hold one)
    // may run it anywhere: cigen never followed where, so `.` is every directory it may be in.
    for (script, outside) in [
        (format!("cd .. && {PIP}"), "README.md"),
        (format!("cd .. && {PIP}"), "lib/b.py"),
        (format!("cd \"$GITHUB_WORKSPACE\" && {PIP}"), "README.md"),
        (format!("cd mod; cd ../../lib; {PIP}"), "lib/b.py"),
        (format!("pushd ..; {PIP}"), "README.md"),
        (format!("eval \"$GO\"; {PIP}"), "README.md"),
        (format!(". ./env.sh; {PIP}"), "README.md"),
    ] {
        assert_eq!(
            moves("pkg", &script, &[outside, "pkg/setup.py"]),
            [true, true],
            "false skip: {script}: editing {outside}"
        );
    }
}

/// A refused line, so the step is read as trusted rather than followed.
const REFUSED: &str = "printf 'export M=%q\\n' \"$M\" >> \"$BASH_ENV\"";

/// A comment's or a message's punctuation isn't a word of the step: `(first line only).` splits to `.` in the
/// raw text, and that once made every tracked file an input of a trusted step at the root.
#[test]
fn a_period_in_a_trusted_steps_comment_names_no_directory() {
    for comment in [
        "# Write it (first line only).",
        "echo m # (first line only).",
        "echo \"the cache has $n checkout(s).\"",
    ] {
        let script = format!("{comment}\n{REFUSED}");
        assert_eq!(
            moves(".", &script, &["README.md", "lib/b.py"]),
            [false, false],
            "{script}: a file the step never names moved the hash"
        );
    }
}

/// A `#` bash reads as text starts no comment, so the directory after it still counts.
#[test]
fn a_hash_that_starts_no_comment_keeps_the_directory_after_it() {
    for named in [
        "cp a#b pkg",
        "echo \"x # y\" pkg",
        "echo '#' pkg",
        "echo ${x#y} pkg",
        "echo $# pkg",
        "cat <<EOF > list\n# pkg\nEOF",
        "echo $'a # b' pkg",
        "echo $\"a # b\" pkg",
        "echo `echo hi #x` pkg",
        "echo \"$(echo \"a # b\")\" pkg",
        "echo $(( 16#ff )) pkg",
    ] {
        let script = format!("{named}\n{REFUSED}");
        assert_eq!(
            moves(".", &script, &["pkg/setup.py", "lib/b.py"]),
            [true, false],
            "false skip: {script}: a file in the directory it names left the hash"
        );
    }
}
