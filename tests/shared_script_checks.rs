//! The shared scripts under `.github/cigen/` that cigen's steps run (#737): the java module's
//! clean-up and the restored-needs unpack. Each fails on its first failing command, as the inline
//! step did under `bash -eo pipefail`, and each step checks the script's sha256 before running
//! it, so a hand edit (which `cigen generate --check` sees, but nothing at runtime did) fails the
//! step rather than run an unchecked script. In mockci.

mod support;

use cigen_mockci::Outcome;
use support::fixture_repo::FixtureRepo;
use support::java::{fixture_for, github_simulator, more_modules, with_modules};
use support::skip::{WORKFLOW, push};

const CLEAN_UP: &str = "Remove the project's artifacts and SNAPSHOTs from Maven's repository";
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

#[test]
fn a_hand_edited_clean_up_script_fails_its_step() {
    let repo = large();
    let script = clean_up_script(&repo);
    let path = repo.path().join(&script);
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{text}echo modified locally\n")).unwrap();
    let (mut sim, _releases) = github_simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("edit"))).unwrap();
    let step = run.job("test").step(CLEAN_UP);
    assert_eq!(step.outcome, Outcome::Failure, "{run}");
    assert!(
        step.log
            .contains("is missing or edited: run cigen generate"),
        "{run}"
    );
    assert!(!step.log.contains("modified locally"), "{run}");
}

#[test]
fn the_clean_up_step_checks_its_script_with_either_sha256_tool() {
    let repo = large();
    let script = clean_up_script(&repo);
    let bytes = std::fs::read(repo.path().join(&script)).unwrap();
    let digest = {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(&bytes))
    };
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    assert_eq!(workflow.matches(&digest).count(), 2, "{workflow}");
    for tool in ["sha256sum", "shasum -a 256"] {
        assert!(workflow.contains(tool), "no {tool}:\n{workflow}");
    }
}

#[test]
fn a_hand_edited_unpack_script_fails_the_dependent() {
    use support::artifacts::{started, unpack_error};
    use support::planner::{change, run};
    let (repo, mut sim) = started();
    let path = repo.path().join(".github/cigen/outputs-unpack.bash");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("exit 0\n{text}")).unwrap();
    let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
    let log = unpack_error(&report);
    assert!(
        log.contains("is missing or edited: run cigen generate"),
        "{log}"
    );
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
