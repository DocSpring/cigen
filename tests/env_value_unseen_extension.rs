//! An `env:` value that is a path whose extension cigen can't see (`tools/a.${{ vars.EXT }}`)
//! may name a script a step runs, so the strict reader refuses the step (#661).

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen validate` in a repository whose job `test` has `steps` (indented as a job's), and
/// the local action `x` with `action` as its `action.yml` when it isn't empty.
fn validate(steps: &str, action: &str) -> std::process::Output {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!("image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n{steps}"),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/a.sh", "echo a\n")
        .write("tools/b.sh", "sh \"$SCRIPT\"\n")
        .write("deploy.sh", "echo deploying\n");
    if !action.is_empty() {
        repo.write(".github/actions/x/action.yml", action);
    }
    repo.commit("initial");
    (support::cigen().current_dir(repo.path()))
        .args(["validate"])
        .output()
        .unwrap()
}

#[test]
fn a_job_steps_env_path_with_an_unseen_extension_is_refused() {
    for value in [
        "tools/a.${{ vars.EXT }}",
        "tools/a.$EXT",
        "./tools/a.${EXT}",
        // A root script (#945's review).
        "deploy.${{ vars.EXT }}",
        "deploy.$EXT",
    ] {
        let steps = format!("  - run: sh tools/b.sh\n    env:\n      SCRIPT: \"{value}\"\n");
        let output = validate(&steps, "");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{value}: {stderr}");
        assert!(stderr.contains("SCRIPT"), "{value}: {stderr}");
    }
}

#[test]
fn an_actions_env_path_with_an_unseen_extension_is_refused() {
    let action = "name: x\ninputs:\n  name:\n    required: true\nruns:\n  using: composite\n  \
                  steps:\n    - run: sh tools/b.sh\n      shell: bash\n      env:\n        \
                  SCRIPT: tools/a.${{ inputs.name }}\n";
    let steps = "  - uses: ./.github/actions/x\n    with:\n      name: ${{ vars.NAME }}\n";
    let output = validate(steps, action);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
}

/// A version or a directory built from an unseen value names no script: the step is read.
#[test]
fn an_unseen_version_or_directory_is_read() {
    for value in [
        "1.0.${{ github.run_number }}",
        "dist/1.0.${{ github.run_number }}",
        "dist/${{ matrix.os }}",
    ] {
        let steps = format!("  - run: sh tools/a.sh\n    env:\n      OUT: \"{value}\"\n");
        let output = validate(&steps, "");
        assert!(output.status.success(), "{value}: {output:?}");
    }
}
