//! Issue #301, the cases a case check must get right beyond one glob alone: a job's other inputs
//! that already hash the file (no refusal), a submodule named in another case (refused, since its
//! pin would never move the hash), a glob that matches some files only ignoring case (a
//! warning), untracked build output outside git (ignored), and a fixed config that reruns on a
//! change.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

fn config(inputs: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: ubuntu-latest\n        inputs: {inputs}\n        steps:\n          \
         - run: {{ name: Run tests, command: make }}\n"
    )
}

fn cigen(dir: &Path, args: &[&str]) -> std::process::Output {
    support::cigen()
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run cigen")
}

fn hash(dir: &Path) -> String {
    let output = cigen(dir, &["hash", "--job", "test"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_glob_another_input_already_covers_is_not_refused() {
    for (inputs, files) in [
        ("['**/*.s', '**/*.S']", &["asm.s"][..]),
        ("['Makefile', 'makefile', 'GNUmakefile']", &["Makefile"][..]),
        ("['readme.md', 'README.md']", &["README.md"][..]),
        ("['[Ss]rc/**']", &["src/a.rs"][..]),
        ("['@g', 'README.md']", &["README.md"][..]),
    ] {
        let repo = FixtureRepo::new();
        let mut text = config(inputs);
        if inputs.contains("@g") {
            text = format!("input_groups:\n  g: ['readme.md']\n{text}");
        }
        repo.write("cigen.yml", &text);
        for file in files {
            repo.write(file, "one\n");
        }
        repo.commit("tree");
        for args in [&["validate"][..], &["generate"][..]] {
            let output = cigen(repo.path(), args);
            assert!(
                output.status.success(),
                "{inputs} {args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        // And the hash follows the file: a change reruns the job.
        let before = hash(repo.path());
        repo.write(files[0], "two\n");
        repo.commit("change");
        assert_ne!(before, hash(repo.path()), "{inputs}");
    }
}

#[test]
fn a_glob_is_refused_when_no_other_input_covers_the_file() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("['makefile', 'GNUmakefile']"))
        .write("Makefile", "all:\n");
    repo.commit("tree");
    for args in [&["validate"][..], &["hash", "--job", "test"][..]] {
        let output = cigen(repo.path(), args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{args:?}: {stderr}");
        assert!(
            stderr.contains("ignoring case it matches `Makefile`"),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn a_submodule_named_in_another_case_is_refused() {
    let source = FixtureRepo::new();
    source.write("f.txt", "1\n");
    source.commit("source");
    let repo = FixtureRepo::new();
    repo.write("README.md", "r\n");
    repo.commit("initial");
    let url = source.path().to_str().unwrap();
    repo.git_output(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        url,
        "vendor/Lib",
    ]);
    repo.commit("submodule");
    for inputs in ["['vendor/lib/**']", "['vendor/lib/f.txt']"] {
        repo.write("cigen.yml", &config(inputs));
        repo.commit("config");
        for args in [&["validate"][..], &["hash", "--job", "test"][..]] {
            let output = cigen(repo.path(), args);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success(), "{inputs} {args:?}: {stderr}");
            assert!(
                stderr.contains("ignoring case it matches `vendor/Lib`"),
                "{inputs} {args:?}: {stderr}"
            );
        }
    }
    // In git's spelling it hashes the pin.
    repo.write("cigen.yml", &config("['vendor/Lib/**']"));
    repo.commit("config");
    assert!(cigen(repo.path(), &["validate"]).status.success());
}

#[test]
fn a_glob_that_matches_some_files_only_ignoring_case_gets_a_warning() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("['Split/**']"))
        .write("Split/one.rs", "1\n")
        .write("split/two.rs", "2\n");
    repo.commit("tree");
    let output = cigen(repo.path(), &["generate"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains("`Split/**` matches `split/two.rs` only ignoring case"),
        "{stderr}"
    );
    // Not when another input hashes it.
    repo.write("cigen.yml", &config("['Split/**', 'split/**']"));
    let output = cigen(repo.path(), &["generate"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("only ignoring case"), "{stderr}");
}

/// Outside git, hashing reads every file on disk, ignored ones too, so the refusal does: a
/// glob that would miss an ignored file in another case is refused, `.gitignore` or not.
#[test]
fn outside_git_the_refusal_sees_ignored_files_as_hashing_does() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("cigen.yml"),
        config("['license', 'src/**']"),
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("node_modules/foo")).unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("node_modules/foo/LICENSE"), "l\n").unwrap();
    std::fs::write(dir.path().join("src/a.rs"), "a\n").unwrap();
    for gitignore in [true, false] {
        let ignore = dir.path().join(".gitignore");
        if gitignore {
            std::fs::write(&ignore, "node_modules/\n").unwrap();
        } else {
            std::fs::remove_file(&ignore).unwrap();
        }
        let output = cigen(dir.path(), &["validate"]);
        assert!(
            !output.status.success(),
            "gitignore {gitignore}: {output:?}"
        );
    }
}

#[test]
fn an_input_group_no_job_uses_is_checked_alone() {
    let repo = FixtureRepo::new();
    let text = format!(
        "input_groups:\n  unused: ['SRC/**']\n{}",
        config("['src/**']")
    );
    repo.write("cigen.yml", &text).write("src/a.rs", "a\n");
    repo.commit("tree");
    let output = cigen(repo.path(), &["validate"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("ignoring case it matches `src/a.rs`"),
        "{stderr}"
    );
}

/// A file whose name isn't UTF-8 matches no pattern, so outside a job's inputs it doesn't stop
/// the case check, and the job still hashes. Linux only: macOS refuses such names.
#[cfg(target_os = "linux")]
#[test]
fn a_non_utf8_name_outside_the_inputs_is_left_alone() {
    use std::os::unix::ffi::OsStrExt;
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("['Src/**']"))
        .write("src/a.rs", "one\n");
    std::fs::write(
        repo.path()
            .join(std::ffi::OsStr::from_bytes(b"notes-\xff.txt")),
        "x",
    )
    .unwrap();
    repo.commit("tree");
    // `Src/**` matches only ignoring case, so the case check must run, and refuses it.
    let output = cigen(repo.path(), &["validate"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("src/a.rs"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    repo.write("cigen.yml", &config("['src/**']"));
    repo.commit("fixed");
    for args in [&["validate"][..], &["generate"][..]] {
        let output = cigen(repo.path(), args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    hash(repo.path());
}
