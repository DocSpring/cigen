//! The shallow checkout command (`circleci: { checkout: { shallow: true } }`) checks out the
//! pipeline's commit, `$CIRCLE_SHA1`, or fails. Falling back to the branch's tip would let a job
//! (a recorder included) hash, test and record a pass for a newer commit than the pipeline's.

mod support;

use cigen_mockci::{Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  checkout:\n    shallow: true\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: cimg/base:current\ninputs: \"src/**/*\"\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n",
    )
    .write("src/test.sh", "echo testing\n")
    .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    sim
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

#[test]
fn a_shallow_checkout_checks_out_the_pipelines_commit() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let report = sim.run_circleci(&push(&sha)).expect("run the pipeline");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    let checkout = &report.job("test").steps[0];
    assert!(
        checkout.log.contains(&format!("Checked out to: {sha}")),
        "{report}"
    );
}

#[test]
fn a_commit_the_remote_doesnt_have_fails_instead_of_checking_out_the_branch() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    // As when the pipeline's commit was force-pushed away: the branch has another tip.
    let missing = "0123456789abcdef0123456789abcdef01234567";
    sim.runner_env("CIRCLE_SHA1", missing);
    let report = sim.run_circleci(&push(&sha)).expect("run the pipeline");
    let setup = report.job("setup");
    assert_eq!(setup.result, Outcome::Failure, "{report}");
    let checkout = &setup.steps[0];
    assert!(
        checkout.log.contains(missing) && !checkout.log.contains("Checked out to:"),
        "{report}"
    );
}

#[test]
fn a_tag_moved_since_the_pipeline_started_fails() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let tagged = repo.commit("initial");
    repo.write("README.md", "# later\n");
    let later = repo.commit("a later commit");
    // The pipeline ran for v1 at `tagged`; by the time a job checks out, v1 points at `later`.
    repo.git_output(&["tag", "-f", "v1", &later]);
    sim.runner_env("CIRCLE_TAG", "v1");
    let report = sim.run_circleci(&push(&tagged)).expect("run the pipeline");
    let setup = report.job("setup");
    assert_eq!(setup.result, Outcome::Failure, "{report}");
    let checkout = &setup.steps[0];
    assert!(
        checkout.log.contains("The tag v1 has moved") && checkout.log.contains(&tagged),
        "{report}"
    );
    assert!(!checkout.log.contains("Checked out to:"), "{report}");
}

/// A job's `checkout: { fetch-depth }` sets its own depth under a shallow project checkout, the
/// way GitHub's `fetch-depth` does (#790): `0` is CircleCI's full `checkout`, and a positive
/// number clones and fetches that many commits. The other jobs stay shallow.
#[test]
fn a_jobs_fetch_depth_sets_its_own_checkout() {
    let repo = fixture();
    let job = |depth: &str| {
        format!(
            "image: cimg/base:current\ncheckout:\n  fetch-depth: {depth}\nsteps:\n  - run:\n      \
             name: Count\n      command: echo \"shallow=$(git rev-parse --is-shallow-repository) \
             commits=$(git rev-list --count HEAD)\"\n"
        )
    };
    repo.write(".cigen/workflows/ci/jobs/history.yml", &job("0"))
        .write(".cigen/workflows/ci/jobs/recent.yml", &job("2"))
        .generate();
    let mut sim = simulator(&repo);
    // More than the shallow command's default fetch depth (10), so a full history shows.
    for n in 1..=12 {
        repo.write("README.md", &format!("# {n}\n"));
        repo.commit(&format!("commit {n}"));
    }
    let sha = repo.commit("last");
    let report = sim.run_circleci(&push(&sha)).expect("run the pipeline");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    let log = |name: &str| {
        (report.job(name).steps.iter())
            .map(|step| step.log.as_str())
            .collect::<String>()
    };
    let history = log("history");
    assert!(history.contains("shallow=false commits=13"), "{history}");
    assert!(
        !log("recent").contains("shallow=false") && log("recent").contains("commits=2"),
        "{}",
        log("recent")
    );
    assert!(
        log("test").contains(&format!("Checked out to: {sha}")),
        "{report}"
    );
}

/// A `fetch-depth` CircleCI can't use is an error, not a shallow checkout the job didn't ask
/// for.
#[test]
fn a_fetch_depth_that_isnt_a_number_is_an_error() {
    let repo = fixture();
    repo.write(
        ".cigen/workflows/ci/jobs/history.yml",
        "image: cimg/base:current\ncheckout:\n  fetch-depth: all\nsteps:\n  - run: git log\n",
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .arg("generate")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains("fetch-depth"), "{stderr}");
}

/// A job's `fetch-depth` is one of its settings, so changing it changes the job's hash and runs
/// the job once, as any other setting does. The files the hash reads are the same at any depth.
#[test]
fn changing_a_jobs_fetch_depth_changes_its_hash() {
    let repo = fixture();
    let hash = |depth: &str| {
        repo.write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: cimg/base:current\ninputs: \"src/**/*\"\ncheckout:\n  fetch-depth: {depth}\n\
                 steps:\n  - run: sh src/test.sh\n"
            ),
        );
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert_ne!(hash("0"), hash("2"));
}

/// A branch build checks the pipeline's commit out on a local branch of that name, as CircleCI's
/// own checkout does (`git checkout --force -B "$CIRCLE_BRANCH" "$CIRCLE_SHA1"`), so a secret
/// scanner can diff against the branch and a job can push back to it. A tag build stays detached.
#[test]
fn a_branch_build_is_on_its_branch_and_a_tag_build_is_detached() {
    let repo = fixture();
    repo.write(
        ".cigen/workflows/ci/jobs/branch.yml",
        "image: cimg/base:current\nsteps:\n  - run:\n      name: Branch\n      command: echo \"head=$(git rev-parse --abbrev-ref HEAD) at $(git rev-parse HEAD)\"\n",
    )
    .generate();
    let mut sim = simulator(&repo);
    let log = |report: &cigen_mockci::PipelineReport| {
        (report.job("branch").steps.iter())
            .map(|step| step.log.as_str())
            .collect::<String>()
    };
    // A new commit each time, so no pass from an earlier pipeline skips the job.
    for branch in ["main", "feature/checkout-branch"] {
        repo.write("README.md", &format!("# {branch}\n"));
        let sha = repo.commit(branch);
        let report = sim
            .run_circleci(&Event::Push {
                branch: branch.into(),
                sha: sha.clone(),
            })
            .expect("run the pipeline");
        assert!(
            log(&report).contains(&format!("head={branch} at {sha}")),
            "{report}"
        );
    }
    repo.write("README.md", "# v1\n");
    let sha = repo.commit("v1");
    repo.git_output(&["tag", "v1", &sha]);
    sim.runner_env("CIRCLE_TAG", "v1");
    let report = sim.run_circleci(&push(&sha)).expect("run the pipeline");
    assert!(
        log(&report).contains(&format!("head=HEAD at {sha}")),
        "{report}"
    );
}
