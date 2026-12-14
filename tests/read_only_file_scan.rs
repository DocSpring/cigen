//! #775: a step that only reads a project file (`cp`, `grep`) doesn't run it, so the scripts the
//! file's text names (a comment is enough) aren't reached, and one that writes `$BASH_ENV`
//! doesn't refuse the steps after it. A step that may run the file still reaches them.

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen validate` for a job whose first step is `first`, then `./tools/check.sh`. `.env.test`'s
/// comment names `tools/versions.sh`, which writes `$BASH_ENV`.
fn validate(first: &str) -> std::process::Output {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['.env.test', 'tools/**']\n        steps:\n          - run: {first:?}\n          \
             - run: ./tools/check.sh\n"
        ),
    )
    .write(".env.test", "# Versions come from tools/versions.sh\nA=1\n")
    .write("tools/versions.sh", "echo \"export V=1\" >> \"$BASH_ENV\"\n")
    .write("tools/check.sh", "echo ok\n");
    repo.commit("a job");
    support::cigen()
        .current_dir(repo.path())
        .args(["validate"])
        .output()
        .unwrap()
}

#[test]
fn a_step_that_only_reads_the_file_leaves_the_job_valid() {
    for first in [
        "cp .env.test .env.development",
        "grep A .env.test",
        "grep -f .env.test tools/check.sh",
        "cat .env.test",
        "head -n 1 .env.test && tail -n 1 .env.test",
        "wc -l .env.test",
        "diff .env.test tools/check.sh || true",
        "cmp .env.test tools/check.sh || true",
        "cat .env.test | grep A",
    ] {
        let output = validate(first);
        assert!(output.status.success(), "{first}: {output:?}");
    }
}

#[test]
fn a_step_that_may_run_the_file_is_still_refused() {
    for first in [
        "source .env.test",
        ". .env.test",
        "sh .env.test",
        "bash .env.test",
        "bash < .env.test",
        "sh -c \"$(cat .env.test)\"",
        "eval \"$(cat .env.test)\"",
        "xargs -a .env.test sh",
        "find . -name .env.test -exec sh {} +",
        "awk '{system($0)}' .env.test",
        "sed e .env.test",
        "sed 's/x/y/w out.sh' .env.test",
        "cat .env.test | sh",
        // A command not on the read-only list.
        "ruby .env.test",
        "my-tool .env.test",
        // A read-only command beside one that runs the file.
        "cat .env.test; sh .env.test",
        // The same file by another spelling: what counts is the path.
        "cat .env.test; sh ./.env.test",
        "cat ./.env.test; . .env.test",
        "cat tools/../.env.test; source .env.test",
        "mkdir -p sub && cd sub && cat ../.env.test && cd .. && sh .env.test",
    ] {
        let output = validate(first);
        let stderr = String::from_utf8_lossy(&output.stderr);
        // The reason itself, not the help that names the variables.
        assert!(
            !output.status.success() && stderr.contains("it runs a file that writes"),
            "{first}: {stderr}"
        );
    }
}

/// A copy, or a file a read-only command writes, is a file the step writes by name: running it,
/// in the same step or a later one, is still refused.
#[test]
fn running_what_a_read_only_command_wrote_is_still_refused() {
    for (first, second) in [
        ("cp tools/versions.sh run.sh && sh run.sh", "true"),
        ("cat tools/versions.sh > run.sh", "sh run.sh"),
        ("cp tools/versions.sh /tmp/run.sh", "sh /tmp/run.sh"),
    ] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
                 inputs: ['tools/**']\n        steps:\n          - run: {first:?}\n          \
                 - run: {second:?}\n          - run: ./tools/check.sh\n"
            ),
        )
        .write("tools/versions.sh", "echo \"export V=1\" >> \"$BASH_ENV\"\n")
        .write("tools/check.sh", "echo ok\n");
        repo.commit("a job");
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["validate"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{first} / {second}: {output:?}");
    }
}
