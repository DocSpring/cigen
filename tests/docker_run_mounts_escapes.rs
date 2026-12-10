//! Mounts that could hide a project file from cigen's hash (#629's review): a `..` from outside
//! the project, a folder holding CircleCI's working directory, a Windows drive, a quote, comment
//! or `${ }` inside `$( )`, nested backticks, and a committed link out of the project. Each one's
//! job runs when the script the container runs changes.

mod support;

use support::container_mounts::{Outcome, hash, outcome, outcome_for, repo_for, write};

/// Round 2 of #629's review: each of these skipped. A `..` from outside the project, a folder
/// holding CircleCI's working directory, a `)` in quotes inside `$( )`, nested backticks, a
/// committed link out of the project, and a Windows drive.
#[test]
fn a_mount_that_may_climb_back_into_the_project_always_runs() {
    for command in [
        r#"docker run --rm -v "/tmp/../home/runner/work/r/r:/w" alpine sh /w/ci/test.sh"#,
        "docker run --rm -v /var/../home/runner:/h alpine ls /h",
        r"docker run --rm -v D:\a\r\r:/w alpine sh /w/ci/test.sh",
        "docker run --rm -v /d/a/r/r:/w alpine sh /w/ci/test.sh",
    ] {
        assert_ne!(outcome(command, "ci/test.sh"), Outcome::Same, "{command}");
    }
    for (command, provider) in [
        (
            "docker run --rm -v /tmp/../home/circleci/project:/w alpine ls /w",
            "circleci",
        ),
        ("docker run --rm -v /tmp/..:/w alpine ls /w", "circleci"),
        (
            "docker run --rm -v /tmp:/t alpine ls /t",
            "circleci:/tmp/project",
        ),
        (
            "docker run --rm -v /usr/src:/t alpine ls /t",
            "circleci:/usr/src/app",
        ),
    ] {
        assert_ne!(
            outcome_for(command, "ci/test.sh", provider),
            Outcome::Same,
            "{command}"
        );
    }
}

#[test]
fn a_quoted_parenthesis_or_nested_backtick_hides_no_run() {
    for command in [
        "X=$(echo \')\' ; docker run --rm -v ./ci:/w alpine sh /w/test.sh)",
        r#"X=$(echo ")" ; docker run --rm -v ./ci:/w alpine sh /w/test.sh)"#,
        "X=$(echo \'(\' ; docker run --rm -v ./ci:/w alpine sh /w/test.sh)",
        r"X=`echo \`docker run --rm -v ./ci:/w alpine sh /w/test.sh\``",
        "X=$((cd . && docker run --rm -v ./ci:/w alpine sh /w/test.sh))",
    ] {
        assert_ne!(outcome(command, "ci/test.sh"), Outcome::Same, "{command}");
    }
}

#[test]
fn a_mount_through_a_link_out_of_the_project_always_runs() {
    #[cfg(unix)]
    for (link, target) in [("up", ".."), ("rootlink", "/")] {
        let command = format!("docker run --rm -v ./{link}:/w alpine ls /w");
        let dir = repo_for(&command, "github");
        std::os::unix::fs::symlink(target, dir.path().join(link)).unwrap();
        let status = cigen::git::command(dir.path())
            .args(["add", "-A"])
            .status()
            .unwrap();
        assert!(status.success());
        let before = hash(dir.path());
        write(dir.path(), "ci/test.sh", "echo two\n");
        assert_ne!(before, hash(dir.path()), "{link} -> {target}");
    }
}

/// Round 3: an apostrophe in a double-quoted word, a `#` comment and a `${ }` inside `$( )`, and a
/// drive given with `-v`.
#[test]
fn quoting_around_a_substitution_hides_no_run() {
    for command in [
        r#"echo "it's $(docker run --rm -v ./ci:/w alpine sh /w/test.sh)""#,
        r#"X="it's $(docker run --rm -v ./ci:/w alpine sh /w/test.sh)""#,
    ] {
        assert_eq!(
            outcome(command, "ci/test.sh"),
            Outcome::Changed,
            "{command}"
        );
    }
    // The strict reader refuses a `${ }` with a `)` in it: the job always runs.
    let command = "X=$(echo ${Y:-)} ; docker run --rm -v ./ci:/w alpine sh /w/test.sh)";
    assert_ne!(outcome(command, "ci/test.sh"), Outcome::Same, "{command}");
    for command in [
        r#"docker run --rm -v "D:\a\r\r:/w" alpine sh /w/ci/test.sh"#,
        r#"docker run --rm -v "D:/a/r/r:/w" alpine sh /w/ci/test.sh"#,
        r#"docker run --rm -v "C:\:/h" alpine ls /h"#,
    ] {
        assert_ne!(outcome(command, "ci/test.sh"), Outcome::Same, "{command}");
    }
}
