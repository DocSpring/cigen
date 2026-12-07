//! Several configs can generate into one directory (GitHub reads only the repository's root
//! `.github/workflows/`). Each generated file's header names its config by its path from the
//! output directory, resolved through symlinks, so one config's `cigen generate` never removes
//! another's files, wherever the configs are and however the directory is reached.

use crate::support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\n";
const JOB: &str = "image: ubuntu-latest\nsteps:\n  - run: echo ok\n";

/// A repository whose root `.cigen` generates `ci.yml`.
fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write(".cigen/workflows/ci/jobs/test.yml", JOB)
        .generate();
    repo
}

/// Writes a config at `dir/.cigen` whose one workflow is `workflow`.
fn config(dir: &Path, workflow: &str) {
    let job = dir.join(format!(".cigen/workflows/{workflow}/jobs/test.yml"));
    std::fs::create_dir_all(job.parent().unwrap()).unwrap();
    std::fs::write(dir.join(".cigen/config.yml"), CONFIG).unwrap();
    std::fs::write(job, JOB).unwrap();
}

fn generate(cwd: &Path, config: &Path, output: &Path) {
    let output = support::cigen()
        .arg("generate")
        .arg("--config")
        .arg(config)
        .arg("--output")
        .arg(output)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

fn workflow(repo: &FixtureRepo, name: &str) -> String {
    std::fs::read_to_string(repo.path().join(format!(".github/workflows/{name}.yml")))
        .unwrap_or_else(|error| panic!("{name}.yml: {error}"))
}

#[test]
fn a_config_inside_the_repository_keeps_the_roots_files() {
    let repo = repo();
    config(&repo.path().join("app"), "app");
    generate(repo.path(), Path::new("app/.cigen"), Path::new("."));
    let app = workflow(&repo, "app");
    assert!(app.contains("# Source: app/.cigen\n"), "{app}");
    repo.generate();
    assert_eq!(workflow(&repo, "app"), app);
    generate(repo.path(), Path::new("app/.cigen"), Path::new("."));
    workflow(&repo, "ci");
}

#[test]
fn a_config_outside_the_output_directory_keeps_its_files() {
    let repo = repo();
    let elsewhere = tempfile::tempdir().unwrap();
    config(elsewhere.path(), "other");
    generate(repo.path(), &elsewhere.path().join(".cigen"), repo.path());
    workflow(&repo, "ci");
    let other = workflow(&repo, "other");
    assert!(other.contains("# Source: ../"), "{other}");
    repo.generate();
    assert_eq!(workflow(&repo, "other"), other);
}

#[test]
fn two_configs_outside_the_output_directory_keep_each_others_files() {
    let repo = repo();
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    config(a.path(), "wa");
    config(b.path(), "wb");
    generate(repo.path(), &a.path().join(".cigen"), Path::new("."));
    generate(repo.path(), &b.path().join(".cigen"), Path::new("."));
    workflow(&repo, "wa");
    workflow(&repo, "wb");
    workflow(&repo, "ci");
}

#[cfg(unix)]
#[test]
fn an_output_directory_reached_through_a_symlink_is_the_same_directory() {
    let repo = repo();
    config(&repo.path().join("app"), "app");
    let links = tempfile::tempdir().unwrap();
    let link = links.path().join("repolink");
    std::os::unix::fs::symlink(repo.path(), &link).unwrap();
    generate(repo.path(), Path::new("app/.cigen"), &link);
    workflow(&repo, "ci");
    assert!(workflow(&repo, "app").contains("# Source: app/.cigen\n"));
}
