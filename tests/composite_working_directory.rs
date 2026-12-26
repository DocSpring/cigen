//! A local composite action's step that sets `working-directory:` runs there, and the paths its
//! `run:` names are read from there (#654). GitHub reads the step's `working-directory` from the
//! workspace, as for a job's own step.

mod support;

use support::fixture_repo::FixtureRepo;

/// A repository whose job `test` uses the local action `x`, whose one step is `step` (its mapping
/// lines, indented for it), with `files`.
fn repo(step: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - uses: ./.github/actions/x\n  \
             - name: Run tests\n    run: echo testing\n",
        )
        .write(
            ".github/actions/x/action.yml",
            &format!("name: x\nruns:\n  using: composite\n  steps:\n{step}"),
        )
        .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("initial");
    repo
}

/// `cigen hash --job test` in `repo`, or `None` when the job has no hash it can reuse (two runs
/// differ).
fn hash(repo: &FixtureRepo) -> Option<String> {
    let once = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let first = once();
    (first == once()).then_some(first)
}

/// Editing `tools/a.sh`, which the step runs from `tools`, changes the job's hash. A root `a.sh`
/// is there too, so reading from the workspace would read the wrong file.
#[test]
fn a_script_run_from_the_steps_working_directory_is_an_input() {
    for directory in [
        "tools",
        "./tools",
        "tools/",
        "${{ github.workspace }}/tools",
    ] {
        let step = format!(
            "    - run: sh ./a.sh\n      shell: bash\n      working-directory: {directory}\n"
        );
        let files = [("tools/a.sh", "echo one\n"), ("a.sh", "echo root\n")];
        let repo = repo(&step, &files);
        let before = hash(&repo);
        assert!(
            before.is_some(),
            "{directory}: the job should skip when nothing changes"
        );
        repo.write("tools/a.sh", "echo two\n");
        repo.commit("edit the script");
        assert_ne!(before, hash(&repo), "{directory}");
    }
}

/// A `working-directory` cigen can't see never skips (`${{ inputs.dir }}` with no default).
#[test]
fn a_working_directory_cigen_cant_see_never_skips() {
    let step = "    - run: sh ./a.sh\n      shell: bash\n      working-directory: ${{ env.DIR }}\n";
    let files = [("tools/a.sh", "echo one\n")];
    let repo = repo(step, &files);
    let output = (support::cigen().current_dir(repo.path()))
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    let skips = output.status.success() && hash(&repo).is_some();
    assert!(!skips, "{output:?}");
}

/// The control: without `working-directory`, the step runs the root `a.sh`, so editing
/// `tools/a.sh` leaves the hash as it was. The test above tells the two folders apart.
#[test]
fn without_a_working_directory_the_root_script_is_read() {
    let step = "    - run: sh ./a.sh\n      shell: bash\n";
    let files = [("tools/a.sh", "echo one\n"), ("a.sh", "echo root\n")];
    let repo = repo(step, &files);
    let before = hash(&repo);
    assert!(before.is_some());
    repo.write("tools/a.sh", "echo two\n");
    repo.commit("edit the other script");
    assert_eq!(before, hash(&repo));
    repo.write("a.sh", "echo changed\n");
    repo.commit("edit the root script");
    assert_ne!(before, hash(&repo));
}
