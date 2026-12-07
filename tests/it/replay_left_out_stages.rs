//! `cigen replay` leaves out a job whose `if:` doesn't hold on a push, and every job that needs
//! it, as generated: a job in a stage that needs that job's stage too.

use crate::support;

use support::fixture_repo::FixtureRepo;
use support::replay::report;

const IMAGE: &str =
    "image: 'rust:latest@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'";

#[test]
fn a_job_in_a_stage_after_a_left_out_job_is_left_out_too() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/config.yml",
            "stages:\n  - name: pre\n  - name: post\n    needs: [pre]\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/pre/setup.yml",
            &format!(
                "{IMAGE}\ninputs: ['src/**']\ngithub:\n  if: github.event_name == 'pull_request'\nsteps:\n  - run: make\n"
            ),
        )
        .write(
            ".cigen/workflows/ci/jobs/post/after.yml",
            &format!("{IMAGE}\ninputs: ['tests/**']\nsteps:\n  - run: make\n"),
        )
        .write("src/a", "v1")
        .write("tests/a", "v1");
    repo.commit_at("c1", 1_767_225_600);
    let report = report(repo.path(), &["--last", "1"], &[]);
    let left_out = &report["left_out_jobs"];
    assert!(left_out["pre/setup"].is_string(), "{report:#}");
    assert!(
        left_out["post/after"]
            .as_str()
            .is_some_and(|reason| reason.contains("pre/setup")),
        "{report:#}"
    );
}
