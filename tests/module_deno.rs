//! The `deno` module end to end on GitHub Actions, in mockci (#1086): a change to the pin reruns
//! the job, from each file it can come from; a new stable release a line takes in reruns it, and
//! an exact pin doesn't move; and a line cigen can't resolve (no stable release, or no list)
//! runs the job every time rather than taking an older release.

mod support;

use support::deno::*;
use support::skip::{WORKFLOW, push, tests_ran};

/// A project's pin files, as (path, text).
type Files = &'static [(&'static str, &'static str)];

/// Runs `repo`'s workflow at `sha` twice: it must run, then skip.
fn runs_then_skips(sim: &mut cigen_mockci::Simulator, sha: &str) {
    let first = sim.run(WORKFLOW, &push(sha)).unwrap();
    assert!(tests_ran(&first), "{first}");
    let second = sim.run(WORKFLOW, &push(sha)).unwrap();
    assert!(!tests_ran(&second), "{second}");
}

#[test]
fn changing_the_pin_reruns_the_job_from_each_file_it_comes_from() {
    let cases: [(Files, &str, &str); 4] = [
        (&[(".dvmrc", "2.1.4\n")], ".dvmrc", "2.2.0\n"),
        (&[(".dvmrc", "2.1\n")], ".dvmrc", "2.2\n"),
        (
            &[
                (".dvmrc", ""),
                (".tool-versions", "node 22.11.0\ndeno 2.1.4\n"),
            ],
            ".tool-versions",
            "node 22.11.0\ndeno 2.2.0\n",
        ),
        (
            &[(".dvmrc", ""), (".tool-versions", "deno v2.1\n")],
            ".tool-versions",
            "deno v2.2\n",
        ),
    ];
    for (files, path, changed) in cases {
        let repo = fixture_with(files, "");
        let mut sim = github_simulator(&repo);
        let _releases = releases(&mut sim);
        runs_then_skips(&mut sim, &repo.commit("initial"));

        repo.write(path, changed);
        let sha = repo.commit(&format!("change {path}"));
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(
            tests_ran(&run),
            "changing {path} to {changed:?} must rerun the job\n{run}"
        );
    }
}

#[test]
fn changing_version_reruns_the_job() {
    let repo = fixture_with(&[(".dvmrc", "")], ": { version: 2.1.4, cache: false }");
    let mut sim = github_simulator(&repo);
    let _releases = releases(&mut sim);
    runs_then_skips(&mut sim, &repo.commit("initial"));

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job(": { version: 2.2.0, cache: false }"),
    )
    .generate();
    let sha = repo.commit("version 2.2.0");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        tests_ran(&run),
        "a new `version:` must rerun the job\n{run}"
    );
}

#[test]
fn changing_deno_json_or_the_lockfile_reruns_the_job_and_other_files_dont() {
    for (path, contents, reruns) in [
        (
            "deno.json",
            "{\"tasks\": {\"check\": \"deno check\"}}\n",
            true,
        ),
        ("deno.lock", "{\"version\": \"5\"}\n", true),
        ("README.md", "# demo\n", false),
    ] {
        let repo = fixture("2.1.4\n", "");
        let mut sim = github_simulator(&repo);
        let _releases = releases(&mut sim);
        runs_then_skips(&mut sim, &repo.commit("initial"));
        repo.write(path, contents);
        let sha = repo.commit(&format!("change {path}"));
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert_eq!(tests_ran(&run), reruns, "changing {path}\n{run}");
    }
}

#[test]
fn a_new_stable_release_a_line_takes_in_reruns_the_job() {
    let repo = fixture("v2.x\n", "");
    let mut sim = github_simulator(&repo);
    let releases = releases(&mut sim);
    let sha = repo.commit("initial");
    runs_then_skips(&mut sim, &sha);

    // Deno 2.2.1 ships; nothing in the repository changes.
    publish_deno(releases.path(), &["v2.2.1", "v2.2.0", "v2.1.4"]);
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&run), "a new Deno 2 must rerun the job\n{run}");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    // A prerelease of the line, a 3.0 and an older 2.1 don't change the newest stable 2.
    publish_deno(
        releases.path(),
        &[
            "v3.0.0",
            "v2.3.0-rc.1",
            "v2.2.1",
            "v2.2.0",
            "v2.1.5",
            "v2.1.4",
        ],
    );
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

#[test]
fn an_exact_pin_holds_still_when_a_release_ships() {
    let repo = fixture("2.1.4\n", "");
    let mut sim = github_simulator(&repo);
    let releases = releases(&mut sim);
    let sha = repo.commit("initial");
    runs_then_skips(&mut sim, &sha);
    publish_deno(releases.path(), &["v2.2.1", "v2.1.5", "v2.1.4"]);
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

#[test]
fn a_line_with_no_stable_release_runs_every_time_rather_than_take_an_older_one() {
    // Only a prerelease of 3 is listed: 3 takes in no stable release, and 2.2.0 isn't taken instead.
    let repo = fixture("3\n", "");
    let mut sim = github_simulator(&repo);
    let _releases = releases(&mut sim);
    let sha = repo.commit("initial");
    for attempt in 1..=2 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(tests_ran(&run), "run {attempt} must run\n{run}");
    }
}

#[test]
fn a_release_list_that_cant_be_fetched_runs_every_time() {
    let repo = fixture("2.x\n", "");
    let mut sim = github_simulator(&repo);
    let missing = tempfile::tempdir().unwrap();
    sim.runner_env(
        "CIGEN_DENO_RELEASES_URL",
        &format!("file://{}", missing.path().join("versions.json").display()),
    );
    let sha = repo.commit("initial");
    for attempt in 1..=2 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(tests_ran(&run), "run {attempt} must run\n{run}");
    }
}

#[test]
fn generate_refuses_a_pin_it_cant_read_and_circleci() {
    for (files, config, expected) in [
        (
            vec![(".dvmrc", "canary\n")],
            "provider: github\n",
            "`.dvmrc`",
        ),
        (
            vec![(".dvmrc", "$(whoami)\n")],
            "provider: github\n",
            "`.dvmrc`",
        ),
        (
            vec![(".dvmrc", "")],
            "provider: github\n",
            "needs a Deno version",
        ),
        (
            vec![(".dvmrc", "2.1.4\n")],
            "provider: circleci\n",
            "GitHub Actions only",
        ),
    ] {
        let repo = support::fixture_repo::FixtureRepo::new();
        repo.write(".cigen/config.yml", config)
            .write(".cigen/workflows/ci/jobs/test.yml", &job(""))
            .write("src/main.ts", "console.log(1);\n");
        for (path, text) in &files {
            if !text.is_empty() {
                repo.write(path, text);
            }
        }
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["generate", "--config", ".cigen"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{files:?}: {stderr}");
        assert!(stderr.contains(expected), "{files:?}: {stderr}");
    }
}
