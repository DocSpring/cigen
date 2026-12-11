//! `GOWORK` wherever a job's steps can get it (#483's second review): in the job's or the
//! workflow's `github:` block's `env:`, which the `go` module reads as it reads the job's
//! `env:`, so the workspace file and the modules it uses move the hash; or for one command or
//! through `$GITHUB_ENV`, which cigen can't place, so the job runs every time.

mod support;

use support::fixture_repo::FixtureRepo;
use support::go::*;

const WORK: &str = "${{ github.workspace }}/ci/go.work";

/// A Go project whose job is `job` (YAML lines), with `ci/go.work` using the root module and
/// `tools/go.mod` beside it, not yet used.
fn project(job: &str) -> FixtureRepo {
    let repo = files("");
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!("image: ubuntu-latest\nmodules:\n  - go\ninputs: [\"src/**\"]\n{job}"),
    )
    .write("ci/go.work", "go 1.23\n\nuse ..\n")
    .write("tools/go.mod", "module example.com/tools\n\ngo 1.23\n");
    repo
}

/// Asserts the workspace file and a module it comes to use each move the hash.
fn workspace_moves(repo: &FixtureRepo) {
    moves("ci/go.work", repo, &|repo| {
        repo.write("ci/go.work", "go 1.23\n\nuse (\n\t..\n\t../tools\n)\n");
    });
    moves("tools/go.mod, which ci/go.work uses", repo, &|repo| {
        repo.write("tools/go.mod", "module example.com/tools\n\ngo 1.24\n");
    });
}

/// Asserts the job's hash is used once: it differs each time, so the job always runs. A step
/// cigen refuses from the config fails `generate` too (`strict_inputs`).
fn runs_every_time(repo: &FixtureRepo, label: &str) {
    repo.generate_unless_refused();
    repo.commit("initial");
    assert_ne!(hash_in(repo), hash_in(repo), "{label} must run every time");
}

#[test]
fn gowork_in_the_job_s_github_env_moves_the_hash() {
    let repo = project(&format!(
        "github:\n  env:\n    GOWORK: {WORK}\nsteps:\n  - run: go test ./...\n"
    ));
    workspace_moves(&repo);
}

#[test]
fn gowork_in_the_workflow_s_github_env_moves_the_hash() {
    let repo = project("steps:\n  - run: go test ./...\n");
    repo.write(
        ".cigen/workflows/ci/config.yml",
        &format!("github:\n  env:\n    GOWORK: {WORK}\n"),
    );
    workspace_moves(&repo);
}

/// The module reads a step's `env:` too, and the inputs' rules accept the value it resolved
/// there rather than running the job every time.
#[test]
fn gowork_in_a_step_s_env_the_job_s_also_sets_moves_the_hash() {
    let repo = project(&format!(
        "env:\n  GOWORK: {WORK}\nsteps:\n  - run: go test ./...\n    env:\n      GOWORK: {WORK}\n"
    ));
    workspace_moves(&repo);
}

/// A step's own `GOWORK` holds for that step only: the job's other steps, and the module's
/// `go mod download`, use the root `go.work` the go command finds (#483's fourth review).
#[test]
fn gowork_in_one_step_s_env_only_runs_the_job_every_time() {
    for value in ["\"off\"", WORK, "auto"] {
        let repo = project(&format!(
            "steps:\n  - run: go vet ./...\n    env:\n      GOWORK: {value}\n  - run: go test ./...\n"
        ));
        repo.write("go.work", "go 1.23\n\nuse (\n\t.\n\t./tools\n)\n");
        runs_every_time(&repo, &format!("GOWORK: {value} in one step's env:"));
    }
    // A step's value other than the job's.
    let repo = project(&format!(
        "env:\n  GOWORK: {WORK}\nsteps:\n  - run: go vet ./...\n    env:\n      GOWORK: \"off\"\n"
    ));
    runs_every_time(&repo, "a step's GOWORK other than the job's");
}

#[test]
fn gowork_set_for_one_command_runs_the_job_every_time() {
    for script in [
        "GOWORK=$PWD/ci/go.work go test ./...",
        "export GOWORK=$PWD/ci/go.work && go test ./...",
        "env GOWORK=ci/go.work go test ./...",
    ] {
        let repo = project(&format!("steps:\n  - run: {script}\n"));
        runs_every_time(&repo, script);
    }
}

#[test]
fn gowork_through_github_env_runs_the_job_every_time() {
    let repo = project(
        "steps:\n  - run: echo \"GOWORK=$GITHUB_WORKSPACE/ci/go.work\" >> \"$GITHUB_ENV\"\n  - run: go test ./...\n",
    );
    runs_every_time(&repo, "GOWORK through $GITHUB_ENV");
}

/// A value the module didn't resolve (here, a job without the module, or `off` for one command)
/// runs the job every time.
#[test]
fn gowork_without_the_module_runs_the_job_every_time() {
    let repo = project("");
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!(
            "image: ubuntu-latest\ninputs: [\"src/**\"]\nenv:\n  GOWORK: {WORK}\nsteps:\n  - run: go test ./...\n"
        ),
    );
    runs_every_time(&repo, "GOWORK without the module");
    let repo = project("steps:\n  - run: GOWORK=off go test ./...\n");
    runs_every_time(&repo, "GOWORK=off for one command");
}

/// A root `go.work` using the root module and `tools`, which `GOWORK: off` in the job's `env:`
/// turns off; `steps` then set it otherwise (#483's third review).
fn off_with_a_root_workspace(steps: &str) -> FixtureRepo {
    let repo = project(&format!("env:\n  GOWORK: \"off\"\nsteps:\n{steps}"));
    repo.write("go.work", "go 1.23\n\nuse (\n\t.\n\t./tools\n)\n");
    repo
}

/// `auto` and an empty value make the go command find the root `go.work` again: when the module
/// resolved `off`, each runs the job every time.
#[test]
fn gowork_auto_or_empty_against_a_resolved_off_runs_the_job_every_time() {
    for (steps, label) in [
        (
            "  - run: GOWORK=auto go test ./...\n",
            "GOWORK=auto for one command",
        ),
        (
            "  - run: GOWORK= go test ./...\n",
            "an empty GOWORK for one command",
        ),
        (
            "  - run: echo GOWORK=auto >> \"$GITHUB_ENV\"\n  - run: go test ./...\n",
            "GOWORK=auto through $GITHUB_ENV",
        ),
    ] {
        runs_every_time(&off_with_a_root_workspace(steps), label);
    }
    let repo = project(&format!(
        "env:\n  GOWORK: {WORK}\nsteps:\n  - run: GOWORK=auto go test ./...\n"
    ));
    runs_every_time(&repo, "GOWORK=auto against a resolved file");
}

/// `auto` the module resolved itself: the root `go.work` and the modules it uses are hashed.
#[test]
fn gowork_auto_in_the_job_s_env_hashes_the_root_workspace() {
    let repo = project("env:\n  GOWORK: auto\nsteps:\n  - run: go test ./...\n");
    repo.write("go.work", "go 1.23\n\nuse (\n\t.\n\t./tools\n)\n");
    moves(
        "tools/go.mod, which the root go.work uses",
        &repo,
        &|repo| {
            repo.write("tools/go.mod", "module example.com/tools\n\ngo 1.24\n");
        },
    );
}

/// `-modfile` reads the `.sum` beside the file it names, which cigen doesn't see.
#[test]
fn a_modfile_on_the_command_line_runs_the_job_every_time() {
    for script in [
        "go test -modfile=ci/go.mod ./...",
        "go build --modfile ci/go.mod ./...",
    ] {
        let repo = project(&format!("steps:\n  - run: {script}\n"));
        runs_every_time(&repo, script);
    }
}

#[cfg(unix)]
#[test]
fn a_path_that_is_a_symbolic_link_is_an_error_naming_it() {
    let repo = files(": { path: svc }");
    repo.write("services/svc/go.mod", "module example.com/svc\n\ngo 1.23\n");
    std::os::unix::fs::symlink("services/svc", repo.path().join("svc")).unwrap();
    repo.commit("link");
    let error = repo.try_generate().unwrap_err();
    assert!(
        error.contains("symbolic link `svc`") && error.contains("path: services/svc"),
        "{error}"
    );
}
