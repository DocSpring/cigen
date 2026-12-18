//! #622, end to end: a script a step runs that git doesn't track (one outside the project, a
//! gitignored one in it, or one CI gets from a cache or the image) is never in the job's hash. A
//! change to it must never leave the job skipping: either cigen refuses the step, or the job runs
//! again. What the local disk holds never decides.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

/// A repository whose `test` job runs each of `steps`, then its tests, with only `src/**` as
/// inputs. `tools/local.sh` is gitignored, and on disk, as a developer's copy would be;
/// `tools/cached.sh` is gitignored and not on disk.
fn repo_with(steps: &[&str]) -> FixtureRepo {
    repo_with_jobs("", "", steps)
}

/// The same, where a `build` job the test job needs uploads `upload` (`dist/app.txt`, or the
/// directory `dist/`) as the artifact `dist`, and the test job downloads the artifact to the
/// project's root before its steps.
fn repo_after_a_download(upload: &str, steps: &[&str]) -> FixtureRepo {
    repo_with_jobs(
        &format!(
            "      build:\n        image: rust:latest\n        inputs: ['lib/**']\n        \
         steps:\n          - run: {{ name: Build, command: 'mkdir -p dist && echo echo built > \
         dist/app.txt' }}\n          - uses: actions/upload-artifact@v4\n            \
         with: {{ name: dist, path: {upload} }}\n"
        ),
        "        needs: [build]\n",
        &[
            &["- uses: actions/download-artifact@v4\n            with: { name: dist }"],
            steps,
        ]
        .concat(),
    )
}

fn repo_with_jobs(before: &str, needs: &str, steps: &[&str]) -> FixtureRepo {
    let steps: String = (steps.iter().enumerate())
        .map(|(index, command)| match command.strip_prefix("- ") {
            Some(step) => format!("          - {step}\n"),
            None => format!("          - run: {{ name: Prepare {index}, command: '{command}' }}\n"),
        })
        .collect();
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: in_job\n    jobs:\n{before}      \
             test:\n        image: rust:latest\n        inputs: ['src/**']\n{needs}        \
             steps:\n{steps}          - run: {{ name: Run tests, command: sh src/test.sh }}\n"
        ),
    )
    .write(
        ".gitignore",
        "tools/local.sh\ntools/cached.sh\nnode_modules/\n",
    )
    .write("tools/local.sh", "echo one\n")
    .write("tools/tracked.sh", "echo tracked\n")
    .write("src/test.sh", "echo testing\n");
    repo
}

#[test]
fn a_script_that_isnt_tracked_runs_the_job_again_when_it_changes_or_is_refused() {
    let cases = [
        ("sh tools/local.sh", "tools/local.sh"),
        ("./tools/local.sh", "tools/local.sh"),
        // A function runs the script where it's called.
        ("check() { sh tools/local.sh; }; check", "tools/local.sh"),
        ("bash -c \"sh tools/local.sh\"", "tools/local.sh"),
        // Not on this machine's disk: CI gets it from a cache or the image.
        ("sh tools/cached.sh", "tools/cached.sh"),
        // A tool no earlier step installs.
        ("./node_modules/.bin/tool", "node_modules/.bin/tool"),
        // bash runs the file named with the backslash; only the Windows reading is tracked.
        ("sh \"tools\\tracked.sh\"", "tools\\tracked.sh"),
    ];
    for (command, script) in cases {
        runs_again_or_is_refused(&repo_with(&[command]), command, script);
    }
    // A needed job's artifact downloaded to the root places only the file it holds, never
    // every script under the root.
    runs_again_or_is_refused(
        &repo_after_a_download("dist/app.txt", &["./tools/local.sh"]),
        "./tools/local.sh after a download",
        "tools/local.sh",
    );
    // An uploaded directory's files land in the root too, but cigen can't list them.
    runs_again_or_is_refused(
        &repo_after_a_download("dist/", &["./tools/local.sh"]),
        "./tools/local.sh after a directory's download",
        "tools/local.sh",
    );
}

fn runs_again_or_is_refused(repo: &FixtureRepo, command: &str, script: &str) {
    if let Err(error) = repo.try_generate() {
        assert!(error.contains(support::REFUSED), "{command}\n{error}");
        return;
    }
    // The runner gets the script from outside the commit: a cache, the image, another
    // checkout. The test puts it there after each checkout.
    let source = tempfile::tempdir().unwrap();
    let file = source.path().join("x.sh");
    std::fs::write(&file, "echo one\n").unwrap();
    let mut sim = simulator(repo);
    sim.provide_file(script, &file);
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(first.job("test").ran(TEST_STEP), "{command}\n{first}");

    std::fs::write(&file, "echo two\n").unwrap();
    repo.write("README.md", "unrelated\n");
    let sha = repo.commit("change the script outside the commit");
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        second.job("test").ran(TEST_STEP),
        "{command}: the script the step runs changed, so the job must run\n{second}"
    );
}

#[test]
fn a_script_the_checkout_has_still_lets_the_job_skip() {
    // A tracked script, and a tool an earlier step installs from a hashed lockfile, still skip
    // on an unrelated change.
    let tracked: &[&[&str]] = &[
        &["sh tools/tracked.sh"],
        &["check() { sh tools/tracked.sh; }; check"],
        &["npm ci", "./node_modules/.bin/tool"],
    ];
    for steps in tracked {
        skips_on_an_unrelated_change(&repo_with(steps), &format!("{steps:?}"));
    }
    // The file a needed job's artifact holds, downloaded to the root (`dist/app.txt` lands as
    // `app.txt`).
    skips_on_an_unrelated_change(
        &repo_after_a_download("dist/app.txt", &["sh app.txt"]),
        "sh app.txt",
    );
}

fn skips_on_an_unrelated_change(repo: &FixtureRepo, steps: &str) {
    repo.write(
        "package.json",
        "{\"devDependencies\": {\"tool\": \"1.0.0\"}}\n",
    )
    .write("package-lock.json", "{\"lockfileVersion\": 3}\n");
    if let Err(error) = repo.try_generate() {
        panic!("{steps}\n{error}");
    }
    let mut sim = simulator(repo);
    sim.provide_command(
        "npm",
        "mkdir -p node_modules/.bin\nprintf 'echo tool\\n' > node_modules/.bin/tool\n\
             chmod +x node_modules/.bin/tool\n",
    )
    .unwrap();
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(first.job("test").ran(TEST_STEP), "{steps}\n{first}");

    repo.write("README.md", "unrelated\n");
    let sha = repo.commit("an unrelated change");
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        !second.job("test").ran(TEST_STEP),
        "{steps}: nothing the job reads changed, so it must skip\n{second}"
    );
}

#[test]
fn a_script_outside_the_project_is_refused() {
    // mockci can't put a file outside the workspace, so this checks the refusal itself: under
    // `strict_inputs` a job that can't be placed is an error.
    for command in [
        "bash -e ../other/x.sh",
        "sudo sh ../other/x.sh",
        "sh ~/x.sh",
        "../other/x.sh",
    ] {
        let error = repo_with(&[command]).try_generate().unwrap_err();
        assert!(
            error.contains("a script the step runs"),
            "{command}\n{error}"
        );
    }
}

#[test]
fn a_script_git_doesnt_have_is_refused_whatever_this_disk_holds() {
    // mockci puts a provided script on CI's disk before the hash step, where the walk hashes it,
    // so the runs above can't tell this apart: a cache restored in a later step would come after
    // the hash. The verdict at generate must not depend on the local disk.
    for command in [
        // Ignored, on this disk.
        "sh tools/local.sh",
        // Ignored, not on this disk.
        "sh tools/cached.sh",
        // bash runs `tools\tracked.sh`, which nothing has; only the Windows reading is tracked.
        "sh \"tools\\tracked.sh\"",
    ] {
        let error = repo_with(&[command]).try_generate().unwrap_err();
        assert!(
            error.contains("a script the step runs"),
            "{command}\n{error}"
        );
    }
}
