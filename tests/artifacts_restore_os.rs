//! A Windows or macOS job that needs a Linux producer the plan skipped (#861, DIRECTION.md
//! "Restoring a skipped producer's outputs"). The producer saves its entry on a GitHub-hosted
//! Linux runner as before. A GitHub-hosted Windows job restores it with `enableCrossOsArchive`
//! and unpacks the tar where it lands, three folders above its workspace. A macOS job unpacks
//! with `gtar`. mockci models both: a Windows restore finds a Linux entry only with
//! `enableCrossOsArchive`, and the entry lands where a hosted Linux producer's layout puts it.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::artifacts::{ENTRIES, ran, test_log};
use support::fixture_repo::FixtureRepo;
use support::planner::{change, green, run};
use support::skip::{push, simulator};

/// `build` (on `build_runs_on`, a `github: runs-on:`) makes `dist/` and `out/sub/` and lists
/// them in `artifacts:`; `test`, on the runner `image`, needs it and uses them.
fn fixture(build_runs_on: &str, image: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             build:\n        github:\n          runs-on: {build_runs_on}\n        \
             inputs: ['src/**']\n        \
             artifacts: [{{path: dist}}, {{path: out}}]\n        steps:\n          \
             - run: {{ name: Build, command: 'mkdir -p dist out/sub && cp src/app.txt dist/ && touch out/sub/made' }}\n      \
             test:\n        image: {image}\n        needs: [build]\n        inputs: ['tests/**']\n        steps:\n          \
             - run: {{ name: Run tests, command: sh tests/test.sh, shell: bash }}\n"
        ),
    )
    // Windows checks out with `core.autocrlf=true`, which would end the script's lines in CR.
    .write(".gitattributes", "*.sh text eol=lf\n")
    .write("src/app.txt", "version one\n")
    .write(
        "tests/test.sh",
        "echo \"dist holds $(cat dist/app.txt)\"\ntest -f out/sub/made\n",
    )
    .generate();
    repo
}

/// The fixture after a first push, which runs both and saves `build`'s entry.
fn started(build_runs_on: &str, image: &str) -> (FixtureRepo, Simulator) {
    let repo = fixture(build_runs_on, image);
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &push(&repo.commit("initial")));
    green(&first);
    assert_eq!(ran(&first), ["build", "test"], "{first}");
    assert!(
        test_log(&first).contains("dist holds version one"),
        "{first}"
    );
    (repo, sim)
}

/// The error `test` failed with, from its inline unpacking step: it never ran its own steps.
fn unpack_error(run: &RunReport) -> String {
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Failure, "{run}");
    assert!(
        !job.ran("Run tests"),
        "the tests ran without the outputs\n{run}"
    );
    job.step("Unpack build's outputs").log.clone()
}

const RUNNERS: [&str; 2] = ["windows-latest", "macos-15"];

#[test]
fn a_windows_or_macos_job_runs_with_the_outputs_of_a_producer_the_plan_skipped() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for image in RUNNERS {
        let (repo, mut sim) = started("ubuntu-latest", image);
        let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
        green(&report);
        assert_eq!(ran(&report), ["test"], "{image}: {report}");
        assert!(
            test_log(&report).contains("dist holds version one"),
            "{image}: {report}"
        );
        let restore = report
            .job("test")
            .step("Restore build's outputs")
            .log
            .clone();
        assert!(
            restore.contains("Cache restored from key: cigen/1/0/build/"),
            "{image}: {restore}"
        );
    }
}

#[test]
fn a_change_to_the_producers_inputs_runs_it() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for image in RUNNERS {
        let (repo, mut sim) = started("ubuntu-latest", image);
        let report = run(
            &mut sim,
            &push(&change(&repo, "src/app.txt", "version two\n")),
        );
        green(&report);
        assert_eq!(ran(&report), ["build", "test"], "{image}: {report}");
        assert!(
            test_log(&report).contains("dist holds version two"),
            "{image}: {report}"
        );
        // Then only `test`'s inputs change: it restores the new outputs.
        let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
        assert_eq!(ran(&report), ["test"], "{image}: {report}");
        assert!(
            test_log(&report).contains("dist holds version two"),
            "{image}: {report}"
        );
    }
}

#[test]
fn an_evicted_entry_runs_the_producer_or_fails_the_dependent() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for image in RUNNERS {
        // Evicted before the plan: `build` runs.
        let (repo, mut sim) = started("ubuntu-latest", image);
        assert_eq!(sim.evict_cache_entries(ENTRIES).unwrap(), 1);
        let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
        green(&report);
        assert_eq!(ran(&report), ["build", "test"], "{image}: {report}");

        // Evicted after the plan: `test` fails with the cause and the fix.
        let (repo, mut sim) = started("ubuntu-latest", image);
        sim.evict_cache_before("test", ENTRIES);
        let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
        let log = unpack_error(&report);
        for says in [
            "test uses the outputs of build, which the plan skipped on its pass for hash ",
            ") is gone",
            "Re-run all jobs",
        ] {
            assert!(log.contains(says), "{image}: lacks {says:?}:\n{log}");
        }
    }
}

/// An entry whose tar lacks an output fails the dependent with the output's name.
#[test]
fn an_entry_without_an_output_fails_the_dependent() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for image in RUNNERS {
        let (repo, mut sim) = started("ubuntu-latest", image);
        let stored = sim.cached_copy(ENTRIES, 0).unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let status = std::process::Command::new("sh")
            .arg("-c")
            .arg(
                "mkdir -p dist && echo x > dist/app.txt && tar -cf \"$0\" $(ls) && { tar -tf \"$0\"; tar -tf \"$0\" | awk 'END { print \"members \" NR }'; } > .cigen-outputs-manifest && tar -rf \"$0\" .cigen-outputs-manifest",
            )
            .arg(&stored)
            .current_dir(scratch.path())
            .status()
            .unwrap();
        assert!(status.success());
        let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
        let log = unpack_error(&report);
        assert!(log.contains("has no out"), "{image}:\n{log}");
    }
}

/// A producer on a self-hosted Linux runner saves its entry from another folder layout, which a
/// Windows or macOS job can't read: the plan runs the producer whenever such a job runs (the job
/// takes the run artifact), and `cigen generate` warns. A Linux job still restores it. (Where cigen can't tell, the unpack fails
/// closed with "its cache entry is gone": `restore_scripts_os_tests.rs`.)
#[test]
fn a_producer_off_hosted_linux_runs_for_a_windows_or_macos_job() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for image in RUNNERS {
        let (repo, mut sim) = started("[self-hosted, linux, X64]", image);
        let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
        green(&report);
        assert_eq!(ran(&report), ["build", "test"], "{image}: {report}");
        assert!(
            test_log(&report).contains("dist holds version one"),
            "{image}: {report}"
        );
        let warnings = generate_warnings(&repo);
        assert!(
            warnings.contains("`build` doesn't run on one, so `build` runs whenever `test` does"),
            "{image}: {warnings}"
        );
    }

    let (repo, mut sim) = started("[self-hosted, linux, X64]", "ubuntu-latest");
    let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
    green(&report);
    assert_eq!(ran(&report), ["test"], "{report}");
}

/// A macOS job unpacks with `gtar`: mockci's macOS `tar` is bsdtar's, which refuses
/// `--skip-old-files`, so an unpack with it would fail the job.
#[test]
fn a_macos_job_unpacks_with_gtar() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let (repo, mut sim) = started("ubuntu-latest", "macos-15");
    let report = run(&mut sim, &push(&change(&repo, "tests/more.txt", "1\n")));
    green(&report);
    assert_eq!(ran(&report), ["test"], "{report}");
    assert!(
        test_log(&report).contains("dist holds version one"),
        "{report}"
    );
}

/// What `cigen generate` prints for the fixture.
fn generate_warnings(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .args(["generate", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}
