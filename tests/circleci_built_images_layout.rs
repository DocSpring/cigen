//! A build job in a subfolder of `.cigen/workflows/<name>/jobs/` (`images/base`) runs as `base`:
//! the jobs that run in its image, named by id or as a sibling, find it under that name, so the
//! setup job fills their tags in (#684's first review).

mod support;

use cigen_mockci::{Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;

#[test]
fn a_build_job_in_a_subfolder_is_found_by_its_generated_name() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(
            ".cigen/workflows/ci/jobs/images/base.yml",
            "image: cimg/base:current\n\
             inputs: ['docker/base/**']\n\
             image_output: { name: example/base, tag: 'base-{hash}' }\n\
             steps:\n  - run: echo \"pushing $CIGEN_IMAGE\"\n",
        )
        // By id, from another folder, as a matrix job.
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: { built_by: images/base }\n\
             inputs: ['src/**']\n\
             matrix:\n  ruby: ['3.3', '3.4']\n\
             steps:\n  - run: echo testing\n",
        )
        // As a sibling, from the same folder.
        .write(
            ".cigen/workflows/ci/jobs/images/user.yml",
            "image: { built_by: base }\n\
             inputs: ['src/**']\n\
             steps:\n  - run: echo using\n",
        )
        .write("docker/base/Dockerfile", "FROM debian\n")
        .write("src/app.txt", "one\n")
        .generate();
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let report = sim
        .run_circleci(&Event::Push {
            branch: "main".into(),
            sha,
        })
        .expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    let pushed: String = report
        .job("base")
        .steps
        .iter()
        .find_map(|step| {
            step.log
                .lines()
                .find_map(|line| line.trim().strip_prefix("pushing "))
                .map(str::to_string)
        })
        .unwrap_or_else(|| panic!("base pushed nothing: {report}"));
    assert!(pushed.starts_with("example/base:base-"), "{pushed}");
    for job in ["test-3_3", "test-3_4", "user"] {
        assert_eq!(report.job(job).result, Outcome::Success, "{job}: {report}");
        assert_eq!(
            report.job(job).image.as_deref(),
            Some(pushed.as_str()),
            "{job}"
        );
    }
}
