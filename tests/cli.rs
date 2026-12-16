mod support;

use std::fs;
use tempfile::tempdir;
use trycmd::TestCases;

#[test]
fn cli_coverage() {
    let cases = TestCases::new();
    // Ensure cigen resolves to compiled bin
    cases.register_bin("cigen", std::path::Path::new(env!("CARGO_BIN_EXE_cigen")));
    // Stable env
    cases.env("CIGEN_SKIP_CIRCLECI_CLI", "1");

    cases.env(
        "CIGEN_PLUGIN_DIR",
        support::plugin_dir().display().to_string(),
    );
    // Inside a git hook, an inherited GIT_DIR would point `cigen hash` at this repository.
    // trycmd can't unset a variable, so point it nowhere: git fails and patterns are matched
    // on the filesystem, as they are in the sandboxes, which aren't repositories.
    let no_git = support::repo_root().join("target/no-git-here");
    cases.env("GIT_DIR", no_git.display().to_string());
    // Run inside GitHub Actions, the cases mustn't see it: the checkout guard would find the
    // sandboxes aren't `GITHUB_SHA` (`cigen::checkout_guard`). trycmd can't unset it either.
    cases.env("GITHUB_ACTIONS", "");
    // Stand-in image digests, so no case asks a real registry.
    cases.env("CIGEN_IMAGE_DIGESTS", support::image_digests_url());
    cases.env("CIGEN_ACTION_REFS_FILE", support::action_refs_url());
    cases.env("CIGEN_ACTION_FILES", support::action_files_url());
    // Refresh the snapshots after an intended change with
    // `TRYCMD=overwrite cargo test --test cli -- cli_coverage`, and review the diff.
    cases.case("tests/cmd/*.trycmd");
}

#[test]
fn generate_fails_when_no_provider_is_configured() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("cigen.yml"),
        "workflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        steps:\n          - run: cargo test\n",
    )?;
    let output = tempdir()?;

    let assert = support::cigen()
        .current_dir(dir.path())
        .args(["generate", "--config", "cigen.yml", "--output"])
        .arg(output.path())
        .assert()
        .failure();
    let stderr = String::from_utf8(assert.get_output().stderr.clone())?;
    assert!(stderr.contains("no CI provider configured"), "{stderr}");
    assert_eq!(
        fs::read_dir(output.path())?.count(),
        0,
        "nothing is written"
    );
    Ok(())
}

#[test]
fn generate_writes_into_the_configs_project_from_any_directory()
-> Result<(), Box<dyn std::error::Error>> {
    let project = tempdir()?;
    let elsewhere = tempdir()?;
    fs::create_dir_all(project.path().join(".cigen/workflows/ci/jobs"))?;
    fs::write(
        project.path().join(".cigen/config.yml"),
        "provider: github\n",
    )?;
    fs::write(
        project.path().join(".cigen/workflows/ci/jobs/test.yml"),
        "image: rust:latest\nsteps:\n  - run:\n      name: Test\n      command: cargo test\n",
    )?;

    support::cigen()
        .current_dir(elsewhere.path())
        .args(["generate", "--config"])
        .arg(project.path().join(".cigen"))
        .assert()
        .success();

    assert!(project.path().join(".github/workflows/ci.yml").is_file());
    assert!(!elsewhere.path().join(".github").exists());
    Ok(())
}
