//! #523: a script one step runs that writes `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV`
//! changes later steps' `PATH` or environment where cigen can't read it, so the job can't skip:
//! `sh tools/setup_path.sh` adding the project's `bin` to `PATH`, then `make`, runs
//! `bin/make`. A script that writes none leaves the job skipping.

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen hash --job test` for a job that runs `tools/setup.sh` holding `script` and then
/// `make`.
fn hash(script: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n          - run: sh tools/setup.sh\n          - run: make\n",
    )
    .write("tools/setup.sh", script)
    .write("bin/make", "#!/bin/sh\necho not make\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("a job");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The job is unhashable: a new hash on every run of the same commit.
fn never_skips(script: &str) {
    assert_ne!(hash(script), hash(script), "{script}");
}

#[test]
fn a_script_that_writes_an_environment_file_leaves_later_steps_unfollowed() {
    for script in [
        "echo \"$PWD/bin\" >> \"$GITHUB_PATH\"\n",
        "echo \"PATH=$PWD/bin:$PATH\" >> $GITHUB_ENV\n",
        "echo 'export PATH=bin:$PATH' >> \"${BASH_ENV}\"\n",
    ] {
        never_skips(script);
    }
}

#[test]
fn a_script_that_writes_none_leaves_the_job_skipping() {
    let script = "echo setting up\n";
    assert_eq!(hash(script), hash(script));
}
