//! The `java` module's clean-up (the project's own artifacts and every SNAPSHOT, removed after the
//! restore and before the save) lists one folder per reactor pom. Keycloak's 183 poms made the
//! list about 10 KB, written twice into every java job, and took its workflow past GitHub's limit
//! on a workflow file's size. On a runner that can read cigen's shared files, the module's local
//! actions run one generated script under `.github/cigen/steps/`, named by the digest of what it
//! runs, so a change to the list (a reactor pom added) is a new script, and the job's hash moves
//! with it. Windows jobs run it too. A container job carries the steps inline and runs the script
//! once the list is longer than the line that runs it; a job whose checkout may move cigen's files
//! runs the list inline.

mod support;

use support::fixture_repo::FixtureRepo;
use support::java::{fixture_for, more_modules, with_modules};

/// The `run:` of each step named `name` in `job` of the generated workflow.
fn runs(repo: &FixtureRepo, job: &str, name: &str) -> Vec<String> {
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&workflow).unwrap();
    workflow["jobs"][job]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter(|step| {
            step["name"]
                .as_str()
                .is_some_and(|step| step.starts_with(name))
        })
        .map(|step| step["run"].as_str().unwrap().to_string())
        .collect()
}

/// The two inline clean-up steps' `run:` in `job`, which must be the same.
fn clean_up(repo: &FixtureRepo, job: &str) -> String {
    let runs = runs(repo, job, "Remove the project's artifacts and SNAPSHOTs");
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!(runs[0], runs[1]);
    runs[0].clone()
}

/// The script an inline clean-up step runs, by its path from the repository's root.
fn script(run: &str) -> String {
    run.strip_prefix("sh \"$GITHUB_WORKSPACE/")
        .and_then(|rest| rest.strip_suffix("\"\n"))
        .unwrap_or_else(|| panic!("the clean-up doesn't run a shared script: {run}"))
        .to_string()
}

/// The script `job`'s `java-restore` step hands the actions.
fn action_script(repo: &FixtureRepo, job: &str) -> String {
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let parsed: serde_yaml::Value = serde_yaml::from_str(&workflow).unwrap();
    parsed["jobs"][job]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|step| step["uses"].as_str() == Some("./.github/cigen/java-restore"))
        .and_then(|step| step["with"]["clean"].as_str())
        .unwrap_or_else(|| panic!("no java-restore step:\n{workflow}"))
        .to_string()
}

/// An image the job runs in as a container, where the module's steps are inline.
const CONTAINER: &str = "eclipse-temurin:21";

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .args(["explain", "test", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{stdout}");
    stdout
        .lines()
        .find_map(|line| line.strip_prefix("Hash: "))
        .unwrap_or_else(|| panic!("no hash in:\n{stdout}"))
        .to_string()
}

/// Checks the `test` job (on `image`) out under `src`, where cigen's files may not be.
fn move_checkout(repo: &FixtureRepo, image: &str) {
    let job = ".cigen/workflows/ci/jobs/test.yml";
    let text = std::fs::read_to_string(repo.path().join(job)).unwrap();
    repo.write(
        job,
        &text.replace(
            &format!("image: {image}\n"),
            &format!("image: {image}\ncheckout:\n  path: src\n"),
        ),
    );
}

/// The size of the generated workflow, in bytes.
fn workflow_bytes(repo: &FixtureRepo) -> usize {
    std::fs::read(repo.path().join(".github/workflows/ci.yml"))
        .unwrap()
        .len()
}

#[test]
fn a_container_job_carries_the_steps_and_runs_the_shared_script() {
    // Even two modules' list is longer than the line that runs the script and its line in the
    // job's check.
    let repo = fixture_for("github", CONTAINER, "");
    let path = script(&clean_up(&repo, "test"));
    let text = std::fs::read_to_string(repo.path().join(&path)).unwrap();
    assert!(text.contains("com/example/lib"), "{text}");
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(!workflow.contains("java-restore"), "{workflow}");
    let line = format!("{}  {path}\n", cigen::generated::sha256_hex(&text));
    assert!(workflow.contains(&line), "{workflow}");
}

#[test]
fn the_clean_up_runs_a_shared_script_and_a_new_reactor_pom_makes_a_new_one() {
    let repo = fixture_for("github", "ubuntu-latest", "");
    let mut modules = more_modules(12);
    with_modules(&repo, &modules);
    let first = action_script(&repo, "test");
    assert!(
        first.starts_with(".github/cigen/steps/java-clean-"),
        "{first}"
    );
    let text = std::fs::read_to_string(repo.path().join(&first)).unwrap();
    assert!(
        text.starts_with("#!/bin/sh\n# Generated by cigen"),
        "{text}"
    );
    assert!(text.contains("com/example/lib"), "{text}");
    assert!(!text.contains("com/example/extra"), "{text}");
    repo.commit("initial");
    let before = hash(&repo);

    // Another reactor module: the list, and so the script, changes.
    modules.push("extra".to_string());
    with_modules(&repo, &modules);
    let second = action_script(&repo, "test");
    assert_ne!(first, second);
    let text = std::fs::read_to_string(repo.path().join(&second)).unwrap();
    assert!(text.contains("com/example/extra"), "{text}");
    assert!(
        !repo.path().join(&first).exists(),
        "generate leaves the old script behind"
    );
    repo.commit("a new module");
    assert_ne!(
        hash(&repo),
        before,
        "the job must rerun for a new reactor pom"
    );
}

/// A reactor the size of Keycloak's (183 artifact folders): the shared script makes the job's
/// workflow much smaller than a job whose checkout runs the list inline. The sizes print with
/// `--nocapture`.
#[test]
fn a_keycloak_sized_reactor_shares_its_clean_up() {
    let modules = more_modules(181);
    let shared = fixture_for("github", "ubuntu-latest", "");
    with_modules(&shared, &modules);
    // A checkout that may move cigen's files runs the list inline.
    let inline = fixture_for("github", "ubuntu-latest", "");
    move_checkout(&inline, "ubuntu-latest");
    with_modules(&inline, &modules);
    let script = action_script(&shared, "test");
    let script_bytes = std::fs::read(shared.path().join(&script)).unwrap().len();
    let (shared, inline) = (workflow_bytes(&shared), workflow_bytes(&inline));
    eprintln!(
        "183 folders: workflow {shared} bytes shared, {inline} inline; script {script_bytes}"
    );
    assert!(shared + 10_000 < inline, "{shared} against {inline}");
}

#[test]
fn a_windows_job_runs_the_shared_script_which_stays_lf() {
    let repo = fixture_for("github", "windows-latest", "");
    with_modules(&repo, &more_modules(12));
    let path = action_script(&repo, "test");
    assert!(
        path.starts_with(".github/cigen/steps/java-clean-"),
        "{path}"
    );
    // The job checks the LF file it was generated with, with Git Bash's `sha256sum`, as it does
    // the actions.
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(
        workflow.contains("(sha256sum -c||shasum -a 256 -c)"),
        "{workflow}"
    );
    for file in [
        path.as_str(),
        ".github/cigen/java-restore/action.yml",
        ".github/cigen/java-save/action.yml",
    ] {
        let written = std::fs::read_to_string(repo.path().join(file)).unwrap();
        assert!(!written.contains('\r'), "{written}");
        let line = format!("{}  {file}\n", cigen::generated::sha256_hex(&written));
        assert!(workflow.contains(&line), "{line}\n{workflow}");
    }
    // Git for Windows checks text out with CRLF under `core.autocrlf`, which `sh` refuses: the
    // folder's own attributes keep its files LF in every checkout.
    let attributes =
        std::fs::read_to_string(repo.path().join(".github/cigen/.gitattributes")).unwrap();
    assert!(attributes.ends_with("* text eol=lf\n"), "{attributes}");
    // cigen owns it like its scripts: an edit is drift, and a config with no shared files
    // removes it.
    let path = repo.path().join(".github/cigen/.gitattributes");
    std::fs::write(&path, attributes.replace("eol=lf", "eol=crlf")).unwrap();
    let check = support::cigen()
        .args(["generate", "--config", ".cigen", "--check"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(!check.status.success(), "{check:?}");
    move_checkout(&repo, "windows-latest");
    repo.generate();
    assert!(!path.exists(), "a config with no shared files left it");
}

#[test]
fn a_job_whose_checkout_may_move_the_files_runs_the_clean_up_inline() {
    let repo = fixture_for("github", "ubuntu-latest", "");
    move_checkout(&repo, "ubuntu-latest");
    repo.generate();
    let run = clean_up(&repo, "test");
    assert!(run.contains("com/example/lib"), "{run}");
    assert!(!run.contains(".github/cigen/steps/"), "{run}");
}

#[test]
fn a_jobs_own_step_cant_ask_for_a_shared_script() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n").write(
        ".cigen/workflows/ci/jobs/test.yml",
        "steps:\n  - run:\n      name: Mine\n      command: echo mine\n    cigen-shared-script: mine\n",
    );
    let error = repo.try_generate().unwrap_err();
    assert!(
        error.contains("`cigen-shared-script` is not a GitHub step key"),
        "{error}"
    );
}
