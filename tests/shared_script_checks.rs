//! The shared files under `.github/cigen/` that cigen's steps run (#737): the java module's
//! actions and clean-up, and the restored-needs unpack. Each script fails on its first failing
//! command, as the inline step did under `bash -eo pipefail`. One step per job, right after the
//! checkout, checks the SHA-256 of every file the job runs (but `skip-end` and `install.sh`, which
//! `skip-start` checks), so a hand edit (which `cigen generate --check` sees, but nothing at runtime
//! did) fails the job before any of them runs. In mockci.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::java::{fixture_for, github_simulator, more_modules, with_modules};
use support::skip::{WORKFLOW, push};

const CHECK: &str = "Check cigen's files";
const RESTORE: &str = "Set up Java and restore Maven's caches";
const CLEAN_UP_BEFORE_SAVE: &str = "Remove the project's artifacts and SNAPSHOTs before saving";

/// The java project with a reactor large enough that its clean-up runs from a shared script
/// (a small one's runs inline, `tests/module_java_shared_clean.rs`), generated.
fn large() -> FixtureRepo {
    let repo = fixture_for("github", "ubuntu-latest", "");
    with_modules(&repo, &more_modules(12));
    repo
}

/// The shared script a job's first clean-up step runs, from the repository's root.
fn clean_up_script(repo: &FixtureRepo) -> String {
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let start = workflow
        .find(".github/cigen/steps/java-clean-")
        .unwrap_or_else(|| panic!("no shared clean-up script:\n{workflow}"));
    let end = workflow[start..].find(".sh").unwrap() + start + 3;
    workflow[start..end].to_string()
}

/// An `rm` that can't remove the project's `lib` (a folder it may not change, which root ignores,
/// so a mode can't stand for it here) and removes everything else.
const RM_REFUSES_LIB: &str = r#"for arg in "$@"; do
  case "$arg" in
    com/example/lib) echo "rm: cannot remove '$arg': Permission denied" >&2; exit 1 ;;
  esac
done
exec /bin/rm "$@"
"#;

#[test]
fn a_clean_up_that_cant_remove_an_artifact_fails_its_step() {
    let repo = large();
    let (mut sim, _releases) = github_simulator(&repo);
    sim.provide_command("rm", RM_REFUSES_LIB).unwrap();
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    let job = run.job("test");
    // The build installed `lib` into Maven's repository, and the clean-up can't remove it: the
    // step fails, and the repository, `lib` in it, never goes into the cache.
    let step = job.step(CLEAN_UP_BEFORE_SAVE);
    assert!(step.log.contains("Permission denied"), "{run}");
    assert_eq!(
        step.outcome,
        Outcome::Failure,
        "an artifact the clean-up couldn't remove must fail it\n{run}"
    );
    assert!(!job.ran("Save Maven's repository"), "{run}");
}

/// Runs the large project after `edit` changed its generated files, and returns the run.
fn run_edited(edit: impl FnOnce(&FixtureRepo)) -> RunReport {
    let repo = large();
    edit(&repo);
    let (mut sim, _releases) = github_simulator(&repo);
    sim.run(WORKFLOW, &push(&repo.commit("edit"))).unwrap()
}

/// The job failed at the check, which named a changed file, and nothing of the module ran.
fn failed_at_the_check(run: &RunReport) {
    let job = run.job("test");
    let step = job.step(CHECK);
    assert_eq!(step.outcome, Outcome::Failure, "{run}");
    assert!(
        step.log
            .contains("cigen's files fail their check (above): run cigen generate"),
        "{run}"
    );
    assert!(!job.ran(RESTORE), "{run}");
    // An edited step may be listed, skipped, but none ran.
    for step in job
        .steps
        .iter()
        .filter(|step| step.outcome != Outcome::Skipped)
    {
        let text = format!("{}\n{}", step.name, step.log);
        assert!(!text.contains("modified locally"), "{run}");
    }
}

#[test]
fn a_hand_edited_clean_up_script_fails_the_job_before_it_runs() {
    let run = run_edited(|repo| {
        let path = repo.path().join(clean_up_script(repo));
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{text}echo modified locally\n")).unwrap();
    });
    failed_at_the_check(&run);
}

#[test]
fn a_hand_edited_java_action_fails_the_job_before_it_runs() {
    for action in ["java-restore", "java-save"] {
        let run = run_edited(|repo| {
            let path = repo
                .path()
                .join(format!(".github/cigen/{action}/action.yml"));
            let text = std::fs::read_to_string(&path).unwrap();
            std::fs::write(&path, text.replace("Maven's", "Maven's (modified locally)")).unwrap();
        });
        failed_at_the_check(&run);
    }
}

/// `install.sh` checks only the version it is called with and the release's checksum, both from
/// its own text, and the cigen it installs computes the hash and decides the skip. The job runs it
/// only through `skip-start`, whose install step checks it before it runs it, so the job's check
/// leaves it out, and an edited one fails the job there, before anything of the module runs
/// (`tests/skip_actions_e2e.rs` has the run that would have skipped).
#[test]
fn a_hand_edited_install_script_fails_the_job_before_it_runs() {
    let run = run_edited(|repo| {
        let path = repo.path().join(".github/cigen/install.sh");
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("echo modified locally\n{text}")).unwrap();
    });
    let job = run.job("test");
    assert_eq!(job.step(CHECK).outcome, Outcome::Success, "{run}");
    assert!(!job.step(CHECK).log.contains("install.sh"), "{run}");
    let install = job.step("Install cigen");
    assert_eq!(install.outcome, Outcome::Failure, "{run}");
    assert!(
        install.log.contains(".github/cigen/install.sh: FAILED"),
        "{run}"
    );
    assert!(!install.log.contains("modified locally"), "{run}");
    assert_eq!(job.result, Outcome::Failure, "{run}");
    assert!(!job.ran(RESTORE), "{run}");
}

/// `skip-start` compares both skip actions with the digest the workflow was generated with, but
/// from its own text: edited by hand to drop that comparison, nothing in it would notice. The
/// check covers it, and through it `skip-end` (which runs only after `skip-start` succeeded).
#[test]
fn a_skip_start_edited_to_drop_its_digest_check_fails_the_job_before_it_runs() {
    let run = run_edited(|repo| {
        let path = repo.path().join(".github/cigen/skip-start/action.yml");
        let text = std::fs::read_to_string(&path).unwrap();
        let edited = text.replace(r#" --skip-actions \"\$CIGEN_DIGEST\""#, "");
        assert_ne!(edited, text);
        std::fs::write(&path, format!("{edited}# modified locally\n")).unwrap();
    });
    failed_at_the_check(&run);
    let check = &run.job("test").step(CHECK).log;
    assert!(
        check.contains(".github/cigen/skip-start/action.yml: FAILED"),
        "{run}"
    );
}

#[test]
fn a_missing_shared_file_fails_the_job_before_it_runs() {
    let run = run_edited(|repo| {
        std::fs::remove_file(repo.path().join(clean_up_script(repo))).unwrap();
    });
    failed_at_the_check(&run);
}

#[test]
fn the_unchanged_files_pass_the_check() {
    let run = run_edited(|_| {});
    let job = run.job("test");
    assert_eq!(job.step(CHECK).outcome, Outcome::Success, "{run}");
    assert!(job.ran(RESTORE), "{run}");
    assert_eq!(job.result, Outcome::Success, "{run}");
}

#[test]
fn each_job_checks_each_file_it_runs_once_with_either_sha256_tool() {
    let repo = large();
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let digest_of = |path: &str| {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(
            std::fs::read(repo.path().join(path)).unwrap(),
        ))
    };
    for path in [
        clean_up_script(&repo),
        ".github/cigen/java-restore/action.yml".to_string(),
        ".github/cigen/java-save/action.yml".to_string(),
    ] {
        let line = format!("{}  {path}\n", digest_of(&path));
        assert_eq!(workflow.matches(&line).count(), 1, "{line}\n{workflow}");
    }
    assert_eq!(workflow.matches(CHECK).count(), 1, "{workflow}");
    for tool in ["sha256sum", "shasum -a 256"] {
        assert!(workflow.contains(tool), "no {tool}:\n{workflow}");
    }
}

#[test]
fn a_hand_edited_unpack_script_fails_the_dependent() {
    use support::artifacts::started;
    use support::planner::{change, run};
    let (repo, mut sim) = started();
    let path = repo.path().join(".github/cigen/outputs-unpack.bash");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("exit 0\n{text}")).unwrap();
    let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
    let job = report.job("test");
    assert_eq!(job.result, Outcome::Failure, "{report}");
    let check = &job.step(CHECK).log;
    assert!(
        check.contains("cigen's files fail their check (above): run cigen generate"),
        "{report}"
    );
    assert!(!job.ran("Unpack build's outputs"), "{report}");
}

/// A checkout with `github-server-url`, or an option cigen doesn't know, may hold another tree
/// at the workspace's root, so such a job runs the clean-up inline.
#[test]
fn a_checkout_that_may_move_the_files_runs_the_clean_up_inline() {
    for option in [
        "github-server-url: https://git.example",
        "future-option: on",
    ] {
        let repo = large();
        let job = std::fs::read_to_string(repo.path().join(".cigen/workflows/ci/jobs/test.yml"))
            .unwrap()
            .replace(
                "image: ubuntu-latest\n",
                &format!("image: ubuntu-latest\ncheckout:\n  {option}\n"),
            );
        repo.write(".cigen/workflows/ci/jobs/test.yml", &job)
            .generate();
        let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
        assert!(
            !workflow.contains(".github/cigen/steps/"),
            "{option}: the clean-up runs a shared script\n{workflow}"
        );
        assert!(workflow.contains("com/example/lib"), "{option}\n{workflow}");
    }
}
