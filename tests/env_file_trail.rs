//! #658: a step refused for a file an earlier step ran that writes `$GITHUB_PATH`, `$GITHUB_ENV`
//! or `$BASH_ENV` names that file, and the files the search went through to reach it, so the
//! reader can tell what to move or trust.

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen validate`'s error for a job that runs `first`, then `./tools/check.sh`, with the
/// files given.
fn refusal(first: &str, files: &[(&str, &str)]) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['**']\n        steps:\n          - run: {first:?}\n          \
             - run: ./tools/check.sh\n"
        ),
    )
    .write("tools/check.sh", "echo ok\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(!output.status.success(), "{first}: {stderr}");
    stderr
}

/// A write cigen can't read: a plain `echo` line would be read as the step's own (#586).
const WRITER: (&str, &str) = ("tools/env.sh", "cat tools/v.env >> \"$GITHUB_ENV\"\n");

#[test]
fn the_refusal_names_the_writer_and_how_the_step_reaches_it() {
    let stderr = refusal("sh tools/env.sh", &[WRITER]);
    assert!(
        stderr.contains("`$BASH_ENV` (`tools/env.sh`, which names one)"),
        "{stderr}"
    );
    let stderr = refusal(
        "sh tools/setup.sh",
        &[
            WRITER,
            ("tools/setup.sh", "sh tools/lib.sh\n"),
            ("tools/lib.sh", "sh tools/env.sh\n"),
        ],
    );
    assert!(
        stderr.contains("(`tools/setup.sh` → `tools/lib.sh` → `tools/env.sh`, which names one)"),
        "{stderr}"
    );
}

#[test]
fn the_refusal_says_where_the_search_lost_the_trail() {
    let stderr = refusal(
        "sh tools/setup.sh",
        &[
            ("tools/setup.sh", "D=$(pwd)\nsh \"$D/tools/env.sh\"\n"),
            WRITER,
        ],
    );
    assert!(
        stderr.contains("(`tools/setup.sh`, which runs a script by a path cigen can't see)"),
        "{stderr}"
    );
}

#[test]
fn the_refusal_names_the_step_that_ran_the_writer() {
    // The step that reached the writer is the first; the one refused for it runs after.
    let stderr = refusal("sh tools/env.sh", &[WRITER]);
    assert!(stderr.contains("step 1 (`./tools/check.sh`)"), "{stderr}");
}
