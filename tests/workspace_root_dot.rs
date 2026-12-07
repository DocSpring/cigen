//! A step value of `.` (CircleCI's `persist_to_workspace: { root: . }` and
//! `attach_workspace: { at: . }`, an action's `path: .`) names the working directory. Read as a
//! shell command it would be `.` (`source`) with no file, which fails and can't change
//! directory, so it must not make the job always run (#352).

mod support;

use support::fixture_repo::FixtureRepo;

/// `generate`'s warnings for a repository holding `cigen.yml` and a source file.
fn warnings(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .arg("generate")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_circleci_workspace_at_the_working_directory_skips() {
    let stderr = warnings(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      build:\n        \
         image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          \
         - run: mkdir -p dist && cp src/lib.rs dist/\n          \
         - persist_to_workspace:\n              root: .\n              paths: [dist]\n      \
         test:\n        image: cimg/base:current\n        needs: [build]\n        \
         inputs: ['src/**']\n        steps:\n          - attach_workspace:\n              \
         at: .\n          - run: ls dist\n",
    );
    assert!(!stderr.contains("always runs"), "{stderr}");
}

#[test]
fn an_actions_path_of_dot_skips() {
    let stderr = warnings(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
         - name: Upload\n            uses: actions/upload-artifact@v4\n            \
         with:\n              name: tree\n              path: .\n",
    );
    assert!(!stderr.contains("always runs"), "{stderr}");
}

/// End to end on CircleCI: `build` copies `src/lib.rs` into `dist/` and persists it with
/// `root: .`; `test` attaches it `at: .` and prints it. Both run on the first commit and skip on
/// one that changes nothing they read. A change to `src/lib.rs` reruns both, and `test` reruns
/// though its own inputs (`tests/**`) didn't change: its hash covers `build`'s, whose output it
/// reads.
#[test]
fn a_circleci_workspace_at_the_working_directory_reruns_on_a_change() {
    use cigen_mockci::{Event, Outcome, Simulator};
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(
            ".cigen/workflows/ci/jobs/build.yml",
            "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  \
             - run: mkdir -p dist && cp src/lib.rs dist/lib.rs\n  \
             - persist_to_workspace:\n      root: .\n      paths: [dist]\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: cimg/base:current\nneeds: build\ninputs: [\"tests/**/*\"]\nsteps:\n  \
             - attach_workspace:\n      at: .\n  - run: cat dist/lib.rs\n",
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tests/check.txt", "checked\n")
        .write("README.md", "first\n");
    let warning = support::working_directory::always_runs_warning(&repo);
    assert!(warning.is_none(), "{warning:?}");
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let mut run = |sha: String| {
        let report = sim
            .run_circleci_with(
                &Event::Push {
                    branch: "main".into(),
                    sha,
                },
                serde_json::Map::new(),
            )
            .expect("run the pipeline");
        assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
        report
    };
    let printed = |report: &cigen_mockci::PipelineReport, text: &str| {
        (report.job("test").steps.iter()).any(|step| step.log.contains(text))
    };

    let report = run(repo.commit("initial"));
    for job in ["build", "test"] {
        assert_eq!(report.job(job).result, Outcome::Success, "{job}: {report}");
    }
    assert!(printed(&report, "pub fn one"), "{report}");

    repo.write("README.md", "second\n");
    let report = run(repo.commit("a file neither job reads"));
    assert!(!report.ran("build"), "{report}");
    assert!(!report.ran("test"), "{report}");

    repo.write("src/lib.rs", "pub fn two() {}\n");
    let report = run(repo.commit("change build's input"));
    assert!(report.ran("build"), "{report}");
    assert!(report.ran("test"), "test kept build's old output: {report}");
    assert!(printed(&report, "pub fn two"), "{report}");
}
