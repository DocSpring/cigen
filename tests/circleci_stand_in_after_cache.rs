//! A job with a skipped job in its `after` reads the note that job's stand-in saves under the
//! workflow's id (#908): it finds the note when the job skipped, and nothing when the job ran.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(
            ".cigen/workflows/ci/jobs/visual.yml",
            "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: sh src/visual.sh\n\
             when_skipped:\n  steps:\n    - run: mkdir -p notes && touch notes/visual\n    \
             - save_cache:\n        key: 'note-visual-{{ .Environment.CIRCLE_WORKFLOW_ID }}'\n        \
             paths: [notes]\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/report.yml",
            "image: cimg/base:current\nafter: [visual]\nsteps:\n  - restore_cache:\n      \
             keys: ['note-visual-{{ .Environment.CIRCLE_WORKFLOW_ID }}']\n  - run:\n      \
             name: Finish the report\n      command: |\n        if [ -e notes/visual ]; then echo \"visual: skipped\"; \
             else echo \"visual: ran\"; fi\n",
        )
        .write("src/visual.sh", "echo visual tests pass\n")
        .generate();
    repo
}

fn run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let push = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let report = sim.run_circleci(&push).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(report.job("report").result, Outcome::Success, "{report}");
    report
}

fn said(report: &PipelineReport) -> String {
    report.job("report").step("Finish the report").log.clone()
}

#[test]
fn the_report_finds_the_note_only_when_the_job_skipped() {
    let repo = fixture();
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let sha = repo.commit("initial");

    let first = run(&mut sim, &sha);
    assert_eq!(first.job("visual").result, Outcome::Success, "{first}");
    assert!(said(&first).contains("visual: ran"), "{first}");

    let second = run(&mut sim, &sha);
    assert!(!second.ran("visual"), "{second}");
    assert_eq!(
        second.job("cigen_skipped_visual").result,
        Outcome::Success,
        "{second}"
    );
    assert!(said(&second).contains("visual: skipped"), "{second}");

    // A change runs the job again: the earlier workflow's note isn't found.
    repo.write("src/visual.sh", "echo visual tests pass again\n");
    let changed = repo.commit("change the tests");
    let third = run(&mut sim, &changed);
    assert_eq!(third.job("visual").result, Outcome::Success, "{third}");
    assert!(said(&third).contains("visual: ran"), "{third}");
}
