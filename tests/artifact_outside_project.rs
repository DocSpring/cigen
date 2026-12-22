//! #605: a script run from where a job downloaded an artifact a needed job uploads, outside the
//! project (`/tmp/dist`), is covered by the needed job's hash, which is
//! in this job's: the step is read. Any other way into that directory still refuses it.

mod support;

use support::fixture_repo::FixtureRepo;

/// `build` uploads `dist`; `consume` needs it, downloads it to `path` and runs `steps` after.
fn repo(path: &str, steps: &str) -> FixtureRepo {
    on("        image: ubuntu-latest\n", path, steps)
}

/// [`repo`], with `consume` on the runner `runner` gives.
fn on(runner: &str, path: &str, steps: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: ubuntu-latest\n        \
             inputs: ['scripts/**']\n        steps:\n          - name: Build\n            run: sh scripts/build.sh\n          \
             - uses: actions/upload-artifact@v4\n            with: {{ name: dist, path: dist/ }}\n      consume:\n\
             {runner}        needs: [build]\n        inputs: ['src/**']\n        steps:\n          \
             - uses: actions/download-artifact@v4\n            with: {{ name: dist, path: '{path}' }}\n{steps}"
        ),
    )
    .write("scripts/build.sh", "mkdir -p dist\necho 'echo ran' > dist/run.sh\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("a pipeline");
    repo
}

fn run(script: &str) -> String {
    format!("          - name: Run what build made\n            run: {script}\n")
}

#[test]
fn a_script_from_a_needed_jobs_artifact_outside_the_project_is_read() {
    for (path, script) in [
        ("/tmp/dist", "sh /tmp/dist/run.sh"),
        ("/tmp/dist", "bash /tmp/dist/sub/run.sh --verbose"),
        ("/tmp/dist/", "sh /tmp/dist/run.sh"),
    ] {
        let repo = repo(path, &run(script));
        if let Err(error) = repo.try_generate() {
            panic!("{path} {script}:\n{error}");
        }
    }
}

#[test]
fn any_other_script_there_is_still_refused() {
    for (path, steps) in [
        // Another directory, a climb out, or the temporary directory itself.
        ("/tmp/dist", run("sh /tmp/other/run.sh")),
        ("/tmp/dist", run("sh /tmp/dist/../run.sh")),
        ("/tmp/dist", run("sh /tmp/dist/$SCRIPT")),
        ("/tmp", run("sh /tmp/run.sh")),
        ("/tmp/.", run("sh /tmp/./run.sh")),
        ("/tmp/../tmp", run("sh /tmp/../tmp/run.sh")),
        ("${{ runner.temp }}", run("sh \"$RUNNER_TEMP/run.sh\"")),
        // The runner's temporary directory, spelled with a variable in a script.
        (
            "${{ runner.temp }}/dist",
            run("sh \"$RUNNER_TEMP/dist/run.sh\""),
        ),
        (
            "${{ runner.temp }}/dist",
            run("sh ${RUNNER_TEMP}/dist/run.sh"),
        ),
        // A path cigen can't read, or that climbs.
        ("${{ env.OUT }}/dist", run("sh /tmp/dist/run.sh")),
        ("/tmp/../tmp/dist", run("sh /tmp/dist/run.sh")),
        ("/var/tmp/dist", run("sh /var/tmp/dist/run.sh")),
        // A link out of it.
        (
            "/tmp/dist",
            format!(
                "          - run: ln -s \"$HOME/other\" /tmp/dist/sub\n{}",
                run("sh /tmp/dist/sub/run.sh")
            ),
        ),
        // A second download into it, of an artifact no needed job uploads.
        (
            "/tmp/dist",
            format!(
                "          - uses: actions/download-artifact@v4\n            with: {{ name: other, path: /tmp/dist }}\n{}",
                run("sh /tmp/dist/run.sh")
            ),
        ),
        // Or from another run.
        (
            "/tmp/dist",
            format!(
                "          - uses: actions/download-artifact@v4\n            with: {{ name: dist, path: /tmp/dist, run-id: '1', github-token: x }}\n{}",
                run("sh /tmp/dist/run.sh")
            ),
        ),
        // Something else writes there after the download.
        (
            "/tmp/dist",
            format!(
                "          - run: curl -fsSL -o /tmp/dist/run.sh https://example.com/run.sh\n{}",
                run("sh /tmp/dist/run.sh")
            ),
        ),
        (
            "/tmp/dist",
            format!(
                "          - uses: someone/writes-anywhere@v1\n{}",
                run("sh /tmp/dist/run.sh")
            ),
        ),
    ] {
        let repo = repo(path, &steps);
        assert!(repo.try_generate().is_err(), "{path}:\n{steps}");
    }
}

/// A runner that isn't a new machine for each job may hold an earlier job's `/tmp/dist/run.sh`,
/// which an artifact without one leaves in place: only GitHub-hosted runners count.
#[test]
fn only_a_github_hosted_runner_counts() {
    let script = run("sh /tmp/dist/run.sh");
    let github = |keys: &str| format!("        github:\n{keys}");
    for runner in [
        github("          runs-on: [self-hosted, linux]\n"),
        github("          runs-on: my-larger-runner\n"),
        github("          runs-on: { group: builders }\n"),
        github("          runs-on: ${{ vars.RUNNER }}\n"),
        github(
            "          runs-on: ${{ matrix.os }}\n          strategy:\n            matrix:\n              \
             os: [ubuntu-latest, self-hosted]\n",
        ),
        github("          runs-on: ubuntu-latest\n          container: node:22\n"),
    ] {
        let repo = on(&runner, "/tmp/dist", &script);
        assert!(repo.try_generate().is_err(), "{runner}");
        // A word naming a path there, however it runs, is under a restored directory.
        let repo = on(&runner, "/tmp/dist", &run("nohup /tmp/dist/run.sh"));
        assert!(repo.try_generate().is_err(), "{runner}");
    }
    for runner in [
        "        image: ubuntu-24.04\n".to_string(),
        github("          runs-on: macos-latest\n"),
        github(
            "          runs-on: ${{ matrix.os }}\n          strategy:\n            matrix:\n              \
             os: [ubuntu-latest, macos-15, windows-latest]\n",
        ),
    ] {
        let repo = on(&runner, "/tmp/dist", &script);
        if let Err(error) = repo.try_generate() {
            panic!("{runner}:\n{error}");
        }
    }
}

/// A download by pattern, or by a name cigen can't expand, may be any job's.
#[test]
fn a_download_cigen_cant_tie_to_a_needed_job_is_refused() {
    for with in [
        "{ pattern: 'd*', path: /tmp/dist, merge-multiple: true }",
        "{ name: '${{ github.sha }}', path: /tmp/dist }",
    ] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: ubuntu-latest\n        \
                 inputs: ['scripts/**']\n        steps:\n          - run: sh scripts/build.sh\n          \
                 - uses: actions/upload-artifact@v4\n            with: {{ name: dist, path: dist/ }}\n      consume:\n        \
                 image: ubuntu-latest\n        needs: [build]\n        inputs: ['src/**']\n        steps:\n          \
                 - uses: actions/download-artifact@v4\n            with: {with}\n          - run: sh /tmp/dist/run.sh\n"
            ),
        )
        .write("scripts/build.sh", "mkdir -p dist\n")
        .write("src/lib.rs", "pub fn one() {}\n");
        repo.commit("a pipeline");
        assert!(repo.try_generate().is_err(), "{with}");
    }
}

/// The producer's hash is in the consumer's: a change only the producer reads moves it, so the
/// consumer runs the new script.
#[test]
fn a_change_only_the_producer_reads_moves_the_consumers_hash() {
    let repo = repo("/tmp/dist", &run("sh /tmp/dist/run.sh"));
    repo.generate();
    let hash = |repo: &FixtureRepo| {
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["hash", "--job", "consume"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let before = hash(&repo);
    repo.write(
        "scripts/build.sh",
        "mkdir -p dist\necho 'echo changed' > dist/run.sh\n",
    );
    repo.commit("change what build makes");
    assert_ne!(before, hash(&repo));
}

/// An artifact name no needed job uploads is a write cigen can't list, as before.
#[test]
fn an_artifact_no_needed_job_uploads_is_refused() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      consume:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n          - uses: actions/download-artifact@v4\n            \
         with: { name: dist, path: /tmp/dist }\n          - run: sh /tmp/dist/run.sh\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("a job");
    assert!(repo.try_generate().is_err());
}

/// The message names the command as the project wrote it, with no placeholder before it.
#[test]
fn the_refusal_quotes_only_the_projects_command() {
    let repo = repo("/tmp/dist", &run("sh /tmp/other/run.sh"));
    let error = repo.try_generate().unwrap_err();
    assert!(!error.contains("/tmp/d/x.sh"), "{error}");
    assert!(error.contains("sh /tmp/other/run.sh"), "{error}");
}
