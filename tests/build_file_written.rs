//! #659: under `strict_inputs: false`, a job whose build tool reads a build file the job wrote
//! always runs, as one that runs a script it wrote does. A build tool after any other write is
//! set aside, so the job can skip.

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen hash --job test` for a lenient job with `steps`, twice: whether the hash is the same
/// both times. A job that always runs gets a hash used once.
fn skips(steps: &[&str]) -> bool {
    let steps: String = (steps.iter())
        .map(|run| format!("          - run: {run:?}\n"))
        .collect();
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "strict_inputs: false\nprovider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
             image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n{steps}"
        ),
    )
    .write("src/rules.txt", "all:\n\techo hi\n");
    repo.commit("a job");
    let hash = || {
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    hash() == hash()
}

#[test]
fn a_build_tool_reading_a_build_file_the_job_wrote_always_runs() {
    for steps in [
        &["shuf src/rules.txt -o Makefile; make"][..],
        &["shuf src/rules.txt -o Makefile\nnice make all"],
        // An earlier step wrote it.
        &["shuf src/rules.txt -o Makefile", "make"],
        // As a script the job wrote does.
        &["shuf src/rules.txt -o gen.sh; sh gen.sh"],
    ] {
        assert!(!skips(steps), "{steps:?}");
    }
}

#[test]
fn a_build_tool_after_any_other_write_is_set_aside() {
    for steps in [
        &["shuf src/rules.txt -o out.txt; make"][..],
        &["echo done > out.log\nmake all"],
    ] {
        assert!(skips(steps), "{steps:?}");
    }
}
