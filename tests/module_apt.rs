//! The `apt` module on GitHub Actions, end to end in mockci: a changed package list or pin
//! reruns the job, only `main` saves the `.deb` cache and pull requests read it, a macOS entry
//! installs nothing, shell text in the list is refused, and a job that also lists `playwright`
//! keeps the two caches apart.

mod support;

use cigen_mockci::Outcome;
use predicates::str::contains;
use support::apt::*;
use support::skip::{WORKFLOW, push, tests_ran};

#[test]
fn a_changed_package_list_or_pin_reruns_the_job() {
    let repo = apt_fixture("github", "[libfoo-dev]");
    let mut sim = apt_simulator(&repo);
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(tests_ran(&run));
    assert!(
        install_log(&run, "test").contains("downloaded libfoo-dev 1.0"),
        "{run}"
    );
    assert!(
        !tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()),
        "an unchanged job skips"
    );

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &apt_job("[libfoo-dev, xvfb]"),
    )
    .generate();
    let listed = repo.commit("add xvfb");
    let run = sim.run(WORKFLOW, &push(&listed)).unwrap();
    assert!(tests_ran(&run), "a new package must rerun the job");
    assert!(
        install_log(&run, "test").contains("downloaded xvfb 21.1"),
        "{run}"
    );

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &apt_job("[libfoo-dev=1.1, xvfb]"),
    )
    .generate();
    let pinned = repo.commit("pin libfoo-dev");
    let run = sim.run(WORKFLOW, &push(&pinned)).unwrap();
    assert!(tests_ran(&run), "a new pin must rerun the job");
    assert!(
        install_log(&run, "test").contains("downloaded libfoo-dev 1.1"),
        "{run}"
    );
}

#[test]
fn only_main_saves_the_deb_cache_and_pull_requests_read_it() {
    let repo = apt_fixture("github", "[libfoo-dev]");
    let mut sim = apt_simulator(&repo);
    let base = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&base)).unwrap();
    assert_eq!(
        apt_cache_events(&run, "test"),
        ["restore:miss", "save:saved"],
        "{run}"
    );

    repo.switch("feature", true);
    repo.write("src/main.sh", "echo feature\n");
    let feature = repo.commit("feature change");
    let run = sim
        .run(WORKFLOW, &support::playwright::pr(&feature))
        .unwrap();
    assert!(tests_ran(&run));
    assert!(
        install_log(&run, "test").contains("reused libfoo-dev 1.0"),
        "{run}"
    );
    assert!(!run.job("test").ran(SAVE_STEP), "{run}");
    assert_eq!(apt_cache_events(&run, "test"), ["restore:partial"], "{run}");
}

#[test]
fn a_macos_entry_installs_nothing() {
    let repo = apt_fixture("github", "[libfoo-dev]");
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: ${{ matrix.os }}\ngithub:\n  strategy:\n    matrix:\n      os: [ubuntu-latest, macos-latest]\n\
         modules:\n  - apt: { packages: [libfoo-dev] }\ninputs: \"src/**\"\nsteps:\n  - run:\n      \
         name: Run tests\n      command: echo tests\n",
    )
    .generate();
    let mut sim = apt_simulator(&repo);
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let text = format!("{run}");
    let (mut linux, mut macos) = (0, 0);
    let jobs = (run.jobs.values()).flat_map(|job| std::iter::once(job).chain(&job.entries));
    for job in jobs {
        let has = |name: &str| {
            job.steps
                .iter()
                .any(|step| step.name == name && step.outcome != Outcome::Skipped)
        };
        if !job.steps.iter().any(|step| step.name == "Run tests") {
            continue;
        }
        if job.name.contains("macos") || job.id.contains("macos") {
            macos += 1;
            assert!(!has(INSTALL_STEP), "{text}");
        } else {
            linux += 1;
            assert!(has(INSTALL_STEP), "{text}");
        }
    }
    assert_eq!((linux, macos), (1, 1), "{text}");
}

#[test]
fn shell_text_in_the_package_list_is_refused() {
    for packages in [
        "['foo;rm -rf /']",
        "['$(x)']",
        "['`x`']",
        "['foo bar']",
        "['-y']",
        "['foo=1;x']",
        "['Foo']",
    ] {
        let repo = support::fixture_repo::FixtureRepo::new();
        repo.write(".cigen/config.yml", "provider: github\n")
            .write(".cigen/workflows/ci/jobs/test.yml", &apt_job(packages));
        support::cigen()
            .args(["generate", "--config", ".cigen"])
            .current_dir(repo.path())
            .assert()
            .failure()
            .stderr(contains("modules.0.apt"));
    }
}

/// Each module's prune step runs after its own install, so each order checks one module's prune
/// with the other's files already there.
#[test]
fn playwright_and_apt_keep_their_own_deb_caches() {
    for modules in [
        "  - node\n  - playwright\n  - apt: { packages: [libfoo-dev] }\n",
        "  - apt: { packages: [libfoo-dev] }\n  - node\n  - playwright\n",
    ] {
        let repo = support::playwright::playwright_fixture("");
        repo.write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "modules:\n{modules}inputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      \
                 command: ls \"$HOME/.cache/playwright-debs\" \"$HOME/.cache/cigen-apt-debs\"\n    \
                 trust_inputs: lists the cache folders, outside the project\n"
            ),
        )
        .write("mirror.txt", "libfoo-dev 1.0\n")
        .generate();
        let mut sim = support::playwright::playwright_simulator(&repo);
        provide_apt(&mut sim);
        let sha = repo.commit("initial");
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        let listed = &run.job("test").step("Run tests").log;
        assert!(listed.contains("libnss3_3.98.deb"), "{run}");
        assert!(listed.contains("libfoo-dev_1.0.deb"), "{run}");
        let saved: Vec<&str> = (run.job("test").cache_events.iter())
            .filter(|event| event.action == "save")
            .map(|event| event.key.as_str())
            .collect();
        assert!(
            saved.iter().any(|key| key.starts_with("playwright-debs-"))
                && saved.iter().any(|key| key.starts_with("apt-debs-")),
            "{run}"
        );
    }
}
