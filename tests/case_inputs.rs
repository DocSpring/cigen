//! Issue #301: input globs are case-sensitive on every OS, as git is, but Windows and macOS
//! open `README.MD` when git has `README.md`. An input in the build's spelling would match
//! nothing while the build reads the file, so the job would skip whatever changed in it. A glob
//! that matches no files but matches some in another case is refused, naming git's spelling,
//! and files that differ only in case where an input matches one get a warning.

mod support;

use cigen_mockci::Outcome;
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push, simulator};

fn config(inputs: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: ubuntu-latest\n        inputs: {inputs}\n        steps:\n          \
         - run: {{ name: Run tests, command: ls docs }}\n"
    )
}

fn tree(dir: &Path, inputs: &str) {
    for (path, contents) in [
        ("cigen.yml", config(inputs)),
        ("README.md", "readme".to_string()),
        ("docs/Guide.md", "guide".to_string()),
    ] {
        let full = dir.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, contents).unwrap();
    }
}

fn cigen(dir: &Path, args: &[&str]) -> std::process::Output {
    support::cigen()
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run cigen")
}

#[test]
fn an_input_in_another_case_is_an_error() {
    for (inputs, spelling) in [
        ("['README.MD']", "`README.md`"),
        ("['/readme.md']", "`README.md`"),
        ("['DOCS/**']", "`docs/Guide.md`"),
        ("['docs/guide.md']", "`docs/Guide.md`"),
        ("['*.MD']", "`README.md` and `docs/Guide.md`"),
    ] {
        let repo = FixtureRepo::new();
        tree(repo.path(), inputs);
        repo.commit("tree");
        let dir = tempfile::tempdir().unwrap();
        tree(dir.path(), inputs);
        for root in [repo.path(), dir.path()] {
            for args in [&["hash", "--job", "test"][..], &["validate"][..]] {
                let output = cigen(root, args);
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(!output.status.success(), "{inputs} {args:?}: {stderr}");
                assert!(
                    stderr.contains(&format!("ignoring case it matches {spelling}")),
                    "{inputs} {args:?}: {stderr}"
                );
            }
        }
    }
}

/// `cigen hash --pattern` lists without a config, so the refusal is in the listing itself.
#[test]
fn a_hash_pattern_in_another_case_is_an_error() {
    let repo = FixtureRepo::new();
    tree(repo.path(), "['docs/**']");
    repo.commit("tree");
    let dir = tempfile::tempdir().unwrap();
    tree(dir.path(), "['docs/**']");
    for root in [repo.path(), dir.path()] {
        let output = cigen(root, &["hash", "--pattern", "docs/GUIDE.md"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{stderr}");
        assert!(stderr.contains("spell it as git does"), "{stderr}");
        // A pattern that matches nothing in any case is still fine.
        let output = cigen(root, &["hash", "--pattern", "docs/missing.md"]);
        assert!(output.status.success(), "{output:?}");
    }
}

#[test]
fn files_that_differ_only_in_case_get_a_warning() {
    let repo = FixtureRepo::new();
    tree(repo.path(), "['docs/**']");
    std::fs::write(repo.path().join("docs/guide.md"), "other").unwrap();
    repo.commit("tree");
    let output = cigen(repo.path(), &["generate"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains("`docs/Guide.md` and `docs/guide.md` differ only in case"),
        "{stderr}"
    );
    // Not when no input matches them.
    std::fs::write(repo.path().join("cigen.yml"), config("['README.md']")).unwrap();
    let output = cigen(repo.path(), &["generate"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(!stderr.contains("differ only in case"), "{stderr}");
}

/// The false skip end to end: the workflow is generated while the input's spelling matches,
/// then a commit renames the file to another case, which a Windows or macOS build still opens
/// under the old name. Before #301 the input matched nothing from then on, so the job skipped
/// every later change to the file. Now hashing fails, naming git's spelling: the job goes red
/// rather than skipping, on the rename and on every change after it.
#[test]
fn the_job_runs_when_the_file_changes_after_a_case_rename() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config("['docs/Guide.md']"))
        .write("docs/Guide.md", "guide\n")
        .generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(run.job("test").ran(TEST_STEP), "{run}");

    repo.git_output(&["mv", "docs/Guide.md", "docs/guide.md"]);
    let rename = repo.commit("rename");
    repo.write("docs/guide.md", "changed\n");
    let change = repo.commit("change the guide");
    for sha in [rename, change] {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        let job = run.job("test");
        assert!(!job.ran(SKIP_STEP), "{run}");
        assert_eq!(job.result, Outcome::Failure, "{run}");
        assert!(
            run.to_string()
                .contains("ignoring case it matches `docs/guide.md`"),
            "{run}"
        );
    }
}
