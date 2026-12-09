//! #512, the relief #503's review asked for (Mastodon's shape): a job that downloads an artifact
//! from this run into the project and extracts an archive from it writes only what the needed
//! job built, whose hash is in this one's, so a later step stays readable. An archive a step of
//! this job wrote, or an artifact from elsewhere, is still a write cigen can't name.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::always_runs_warning;

/// The `test` job's warning: it needs `build` when `needs`, and runs `steps` (YAML list items).
fn warning(needs: bool, steps: &str) -> Option<String> {
    let needs = if needs {
        "        needs: [build]\n"
    } else {
        ""
    };
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        \
             inputs: ['src/**']\n        steps:\n          - run: echo built\n      test:\n        \
             image: rust:latest\n        inputs: ['src/**']\n{needs}        steps:\n{steps}"
        ),
    )
    .write("tools/check.sh", "echo checking\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    always_runs_warning(&repo)
}

/// A download of this run's artifact into `path`, `extract` and then a step running the script.
fn steps(path: &str, with: &str, extract: &str) -> String {
    format!(
        "          - uses: actions/download-artifact@v4\n            with:\n              name: assets\n\
         {path}{with}          - run: {extract}\n          - run: sh tools/check.sh\n"
    )
}

const ROOT: &str = "              path: ./\n";

#[test]
fn extracting_this_runs_artifact_leaves_the_job_skipping() {
    for (path, extract) in [
        (ROOT, "tar xvzf artifacts.tar.gz"),
        (ROOT, "tar -xzf ./artifacts.tar.gz"),
        (ROOT, "tar --extract --file=artifacts.tar.gz"),
        ("", "unzip -q artifacts.zip"),
        (
            "              path: dist\n",
            "tar xzf dist/artifacts.tar.gz",
        ),
        (
            "              path: dist\n",
            "tar xzf ./dist/artifacts.tar.gz",
        ),
    ] {
        let steps = steps(path, "", extract);
        assert_eq!(warning(true, &steps), None, "{extract}");
    }
}

#[test]
fn other_archives_and_artifacts_are_still_unnamed() {
    for (needs, path, with, extract) in [
        // Not under the artifact's directory.
        (
            true,
            "              path: dist\n",
            "",
            "tar xzf artifacts.tar.gz",
        ),
        // From another run, or in a job that needs none.
        (
            true,
            ROOT,
            "              run-id: 1\n",
            "tar xzf artifacts.tar.gz",
        ),
        (false, ROOT, "", "tar xzf artifacts.tar.gz"),
        // An archive this job wrote first.
        (
            true,
            ROOT,
            "",
            // In a step of its own, then the extraction in the next.
            "cp src/lib.rs artifacts.tar.gz\n          - run: tar xzf artifacts.tar.gz",
        ),
        // In the same step.
        (
            true,
            ROOT,
            "",
            "cp src/lib.rs artifacts.tar.gz && tar xzf artifacts.tar.gz",
        ),
        (
            true,
            ROOT,
            "",
            "cp src/lib.rs artifacts.zip\n          - run: unzip artifacts.zip",
        ),
        // An archive outside the project, which a cache may have restored.
        (true, ROOT, "", "tar xzf /tmp/artifacts.tar.gz"),
        // A path cigen can't read.
        (true, ROOT, "", "tar xzf \"$ARCHIVE\""),
        (true, ROOT, "", "tar xzf *.tar.gz"),
        (true, ROOT, "", "tar xzf ${ARCHIVE:-artifacts.tar.gz}"),
        // Out of the project through `..`.
        (true, ROOT, "", "tar xzf ../artifacts.tar.gz"),
    ] {
        let steps = steps(path, with, extract);
        assert!(
            warning(needs, &steps).is_some(),
            "{extract} ({with}): no warning"
        );
    }
}
