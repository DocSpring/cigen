//! #664: a project folder a step gives a project script it runs is an input of the job. The
//! script may read or run any file in it (`for f in "$1"/*.sh`), so a file added there reruns
//! the job.

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen hash --job test` for a job that runs `command`, with `tools/check.sh` running every
/// script in the folder it's given, and the files given.
fn hash(command: &str, files: &[(&str, &str)]) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - run: echo hi\n          - run: {command:?}\n"
        ),
    )
    .write("tools/check.sh", "for f in \"$1\"/*.sh; do sh \"$f\"; done\n")
    .write("docs/guide.md", "# Guide\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Whether adding `path` moves the job's hash.
fn moves(command: &str, path: &str) -> bool {
    hash(command, &[]) != hash(command, &[(path, "exit 1\n")])
}

#[test]
fn a_file_added_to_a_folder_a_script_is_given_reruns_the_job() {
    for command in [
        "tools/check.sh tools",
        "./tools/check.sh ./tools/",
        "sh tools/check.sh tools",
        "sudo bash -e tools/check.sh --all tools",
        // As an option's value, in its own word or after `=` (#939 review).
        "tools/check.sh --dir tools",
        "tools/check.sh -d tools",
        "tools/check.sh --dir=tools",
        // The project root: every file.
        "tools/check.sh .",
        "tools/check.sh ./",
        "tools/check.sh \"$GITHUB_WORKSPACE\"",
    ] {
        assert!(moves(command, "tools/x.sh"), "{command}");
    }
    // A folder other than the script's own.
    assert!(moves("tools/check.sh docs", "docs/x.sh"));
}

#[test]
fn a_folder_no_script_is_given_isnt_an_input() {
    for (command, path) in [
        // The script is given nothing.
        ("tools/check.sh", "tools/notes.txt"),
        // A program that isn't a project script.
        ("ls docs", "docs/x.sh"),
        ("echo docs", "docs/x.sh"),
        // A program by a path that isn't a project file.
        ("/usr/local/bin/check docs", "docs/x.sh"),
        // A folder that isn't tracked.
        ("tools/check.sh build", "docs/x.sh"),
    ] {
        assert!(!moves(command, path), "{command} {path}");
    }
}

#[test]
fn explain_names_the_folder() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n          - run: tools/check.sh tools\n",
    )
    .write("tools/check.sh", "for f in \"$1\"/*.sh; do sh \"$f\"; done\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("a job");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("tools/** (a folder a step gives a script"),
        "{stdout}"
    );
}

/// The issue's second case: an earlier step writes into the folder from the previous commit
/// (`git show HEAD~1:tools/x.sh > tools/dl/x.sh`). What it writes isn't in this commit's files,
/// so the job must not skip on a commit that changes only the README.
#[test]
fn a_folder_an_earlier_step_wrote_into_isnt_skipped_for_it() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n          - run: \"mkdir -p tools/dl && git show HEAD~1:tools/x.sh > tools/dl/x.sh\"\n          \
         - run: tools/check.sh tools\n",
    )
    .write("tools/check.sh", "for f in \"$1\"/*.sh; do sh \"$f\"; done\n")
    .write("tools/x.sh", "echo one\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("a job");
    let hash = || {
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    let first = hash();
    repo.write("README.md", "# Readme\n");
    repo.commit("a readme");
    assert_ne!(first, hash());
    assert_ne!(hash(), hash(), "the hash is used once");
}

/// A folder by a value cigen can't see: the strict reader refuses the step, and with
/// `strict_inputs: false` it's set aside, as any such step is (#939 review).
#[test]
fn a_folder_cigen_cant_see_is_refused_or_set_aside() {
    let config = |strict: &str| {
        format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n{strict}        \
             inputs: ['src/**']\n        steps:\n          - run: \"tools/check.sh \\\"$DIR\\\"\"\n"
        )
    };
    let explain = |strict: &str| {
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", &config(strict))
            .write(
                "tools/check.sh",
                "for f in \"$1\"/*.sh; do sh \"$f\"; done\n",
            )
            .write("src/lib.rs", "pub fn one() {}\n");
        repo.commit("a job");
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["explain", "test"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let strict = explain("");
    assert!(strict.contains("It never skips"), "{strict}");
    let lenient = explain("        strict_inputs: false\n");
    assert!(lenient.contains("Steps set aside"), "{lenient}");
}
