//! `pass_store: { s3 }` end to end in mockci, against a fake S3 that checks signatures
//! (`crates/s3fake`). Only a push to the trusted branch (`main`) names the environment holding
//! the write key and records; everything else reads with the repository's read-only key. A pass
//! a pull request (or any other trigger) ran never makes `main` skip, a changed input always runs
//! its job, and a store that misbehaves runs every job with the gate green.

mod support;

use cigen_mockci::{Event, Outcome};
use cigen_s3fake::Mode;
use support::planner::{PLANNED, change, green, ran, run};
use support::s3_store::{ENVIRONMENT, keyed_simulator, object_of, recorded, setup, store_config};
use support::skip::{WORKFLOW, push};

fn pull_request(number: u64, sha: &str) -> Event {
    Event::PullRequest {
        number,
        head: format!("feature-{number}"),
        base: "main".into(),
        sha: sha.into(),
    }
}

fn on(name: &str, sha: &str) -> Event {
    Event::OnBranch {
        name: name.into(),
        branch: "main".into(),
        sha: sha.into(),
    }
}

#[test]
fn main_records_and_skips_until_an_input_changes() {
    let (repo, s3, mut sim) = setup();
    let sha = repo.commit("initial");
    let first = run(&mut sim, &push(&sha));
    green(&first);
    assert_eq!(ran(&first), PLANNED, "{first}");
    assert_eq!(
        first.job("cigen_gate").environment.as_deref(),
        Some(ENVIRONMENT),
        "{first}"
    );
    assert_eq!(recorded(&s3), ["build", "docs", "test"]);

    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert!(ran(&again).is_empty(), "{again}");

    // A changed input runs its job, and the jobs it needs (`build`, for `test`); `docs` skips.
    let tests = change(&repo, "tests/test.sh", "echo testing more\n");
    let changed = run(&mut sim, &push(&tests));
    green(&changed);
    assert_eq!(ran(&changed), ["build", "test"], "{changed}");
    let build = change(&repo, "src/build.sh", "echo building more\n");
    let changed = run(&mut sim, &push(&build));
    green(&changed);
    assert_eq!(ran(&changed), ["build", "test"], "{changed}");
}

/// A pull request reads `main`'s passes, never writes, and its gate names no environment, so the
/// environment's deployment branches never refuse it. What it ran never makes `main` skip.
#[test]
fn a_pull_requests_runs_never_make_main_skip() {
    let (repo, s3, mut sim) = setup();
    let sha = repo.commit("initial");
    let pull = run(&mut sim, &pull_request(1, &sha));
    green(&pull);
    assert_eq!(ran(&pull), PLANNED, "{pull}");
    assert_eq!(pull.job("cigen_gate").environment, None, "{pull}");
    assert_eq!(pull.job("cigen_gate").error, None, "{pull}");
    assert!(s3.objects().is_empty(), "{:?}", s3.objects());
    assert_eq!(s3.refused_writes(), 0);

    // The same tree on `main` runs everything.
    let main = run(&mut sim, &push(&sha));
    green(&main);
    assert_eq!(ran(&main), PLANNED, "{main}");

    // Then a pull request skips on `main`'s passes until it changes an input.
    let pull = run(&mut sim, &pull_request(2, &sha));
    green(&pull);
    assert!(ran(&pull).is_empty(), "{pull}");
    let docs = change(&repo, "docs/build.sh", "echo more docs\n");
    let pull = run(&mut sim, &pull_request(3, &docs));
    green(&pull);
    assert_eq!(ran(&pull), ["docs"], "{pull}");
    assert_eq!(recorded(&s3), ["build", "docs", "test"]);
    let docs_object = object_of(&s3, "docs");
    assert!(
        !String::from_utf8_lossy(&s3.objects()[&docs_object]).contains("refs/pull"),
        "a pull request wrote a pass"
    );
}

/// Every trigger but a push to `main` reads only: `pull_request_target`, `workflow_dispatch` and
/// `schedule` run on `main`'s ref, and still never name the environment or record.
#[test]
fn other_triggers_on_main_never_record() {
    let (repo, s3, mut sim) = setup();
    let sha = repo.commit("initial");
    let target = Event::PullRequestTarget {
        number: 4,
        head: "feature".into(),
        head_sha: sha.clone(),
        base: "main".into(),
        branch: "main".into(),
        sha: sha.clone(),
    };
    for event in [target, on("workflow_dispatch", &sha), on("schedule", &sha)] {
        let report = run(&mut sim, &event);
        green(&report);
        assert_eq!(report.job("cigen_gate").environment, None, "{report}");
        assert!(s3.objects().is_empty(), "{event:?}: {:?}", s3.objects());
    }
    // A push to another branch doesn't either.
    let feature = Event::Push {
        branch: "feature".into(),
        sha: sha.clone(),
    };
    let report = run(&mut sim, &feature);
    green(&report);
    assert!(s3.objects().is_empty());
}

/// A pull request that edits the workflow to reach the write key gets nowhere: naming the
/// environment, its gate is refused by the deployment branches; forcing the record step,
/// `cigen record` sees no trusted push (and the read key couldn't write anyway: `s3_store.rs`).
/// `main` then runs everything.
#[test]
fn a_pull_request_that_rewrites_the_gate_never_writes() {
    let (repo, s3, mut sim) = setup();
    let path = repo.path().join(WORKFLOW);
    let workflow = std::fs::read_to_string(&path).unwrap();
    let named = workflow.replacen(
        &format!("&& '{ENVIRONMENT}' || '' }}}}"),
        &format!("&& '{ENVIRONMENT}' || '{ENVIRONMENT}' }}}}"),
        1,
    );
    assert_ne!(named, workflow, "the gate's environment expression moved");
    std::fs::write(&path, &named).unwrap();
    let sha = repo.commit("name the write environment");
    let pull = run(&mut sim, &pull_request(5, &sha));
    let gate = pull.job("cigen_gate");
    assert_eq!(gate.result, Outcome::Failure, "{pull}");
    assert!(
        gate.error
            .as_deref()
            .unwrap_or_default()
            .contains("not allowed to deploy"),
        "{pull}"
    );
    assert!(s3.objects().is_empty());

    // Forcing the gate's record step instead (it installs cigen on every run, for its check):
    // `cigen record` sees no trusted push.
    let record_if = "if: ${{ env.ACT != 'true' && needs.cigen_plan.result == 'success' && github.event_name == 'push' && github.ref == format('refs/heads/{0}', github.event.repository.default_branch) }}";
    assert_eq!(workflow.matches(record_if).count(), 1, "{workflow}");
    let forced = workflow.replace(record_if, "if: ${{ true }}");
    std::fs::write(&path, &forced).unwrap();
    let sha = repo.commit("force the record");
    let pull = run(&mut sim, &pull_request(6, &sha));
    green(&pull);
    let refused = pull
        .job("cigen_gate")
        .steps
        .iter()
        .any(|step| step.log.contains("isn't a push to a trusted branch"));
    assert!(refused, "{pull}");
    assert!(s3.objects().is_empty());

    let main = run(&mut sim, &push(&sha));
    green(&main);
    assert_eq!(ran(&main), PLANNED, "{main}");
}

/// An object at a pass's key whose body names another key is no pass: the lookup fails, every
/// job runs, and the gate stays green.
#[test]
fn an_object_naming_another_key_skips_nothing() {
    let (repo, s3, mut sim) = setup();
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));
    let (build, test) = (object_of(&s3, "build"), object_of(&s3, "test"));
    let other = format!(
        r#"{{"key": "{}", "sha": "{sha}", "ref": "refs/heads/main"}}"#,
        test.strip_prefix("ci/42/").unwrap()
    );
    s3.put(&build, other.as_bytes());
    let report = run(&mut sim, &push(&sha));
    green(&report);
    assert_eq!(ran(&report), PLANNED, "{report}");
}

#[test]
fn a_store_that_misbehaves_runs_every_job_and_stays_green() {
    for mode in [Mode::Down, Mode::ServerError, Mode::Forbidden, Mode::Slow] {
        let (repo, s3, mut sim) = setup();
        let sha = repo.commit("initial");
        green(&run(&mut sim, &push(&sha)));
        s3.set_mode(mode);
        let report = run(&mut sim, &push(&sha));
        green(&report);
        assert_eq!(ran(&report), PLANNED, "{mode:?}: {report}");
        let warned = report
            .job("cigen_plan")
            .steps
            .iter()
            .any(|step| step.log.contains("every job runs"));
        assert!(warned, "{mode:?}: {report}");
    }
}

/// A fork's pull request gets no secrets: no keys, so the planner doesn't ask the bucket, every
/// job runs, and nothing is written.
#[test]
fn a_fork_without_keys_runs_everything() {
    let (repo, s3, mut sim) = setup();
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));
    let reads = s3.reads();
    sim.fork_pull_requests(true);
    let fork = run(&mut sim, &pull_request(7, &sha));
    green(&fork);
    assert_eq!(ran(&fork), PLANNED, "{fork}");
    assert_eq!(s3.reads(), reads, "a keyless fork asked the bucket");
    assert_eq!(recorded(&s3), ["build", "docs", "test"]);
}

/// Bumping `generation` runs every job: its keys are new.
#[test]
fn a_new_generation_runs_everything() {
    let (repo, s3, mut sim) = setup();
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));
    let config = repo.path().join(".cigen/config.yml");
    let text = std::fs::read_to_string(&config).unwrap();
    let bumped = text.replace(
        &store_config(&s3, ""),
        &format!("{}  generation: 1\n", store_config(&s3, "")),
    );
    assert_ne!(bumped, text);
    std::fs::write(&config, bumped).unwrap();
    repo.generate();
    let sha = repo.commit("generation 1");
    let mut sim = keyed_simulator(&repo);
    let report = run(&mut sim, &push(&sha));
    green(&report);
    assert_eq!(ran(&report), PLANNED, "{report}");
}
