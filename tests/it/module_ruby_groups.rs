//! The `ruby` module's Bundler groups end to end, in mockci on GitHub Actions and CircleCI: a
//! change to the groups (`without`, `with`, `only`, `BUNDLE_WITHOUT` in the job's own `env`, or a
//! committed `.bundle/config`, which Bundler reads first) reruns the job and never restores gems
//! installed for other groups.

use crate::support;

use cigen_mockci::Simulator;
use support::fixture_repo::FixtureRepo;
use support::ruby::*;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const JOB: &str = ".cigen/workflows/ci/jobs/test.yml";

/// The job's file for `image`, with `env` (YAML lines) above it and the module's `params`.
fn job_with(image: &str, env: &str, params: &str) -> String {
    format!("{env}{}", job(image, params))
}

/// Each change to the groups: `(env before, params before, env after, params after, what the
/// install then prints, a file it writes as `(path, contents)`)`.
type Change<'a> = (
    &'a str,
    &'a str,
    &'a str,
    &'a str,
    &'a str,
    Option<(&'a str, &'a str)>,
);

const CHANGES: &[Change] = &[
    (
        "",
        ": { without: [development] }",
        "",
        ": { without: [test] }",
        "WITHOUT=test",
        None,
    ),
    ("", "", "", ": { with: [extra] }", "WITH=extra", None),
    ("", "", "", ": { only: [default] }", "ONLY=default", None),
    (
        "",
        "",
        "env:\n  BUNDLE_WITHOUT: test\n",
        "",
        "WITHOUT=test",
        None,
    ),
    (
        "",
        ": { without: [development] }",
        "",
        ": { without: [development] }",
        "",
        Some((".bundle/config", "---\nBUNDLE_WITHOUT: \"test\"\n")),
    ),
];

/// A run of the workflow on `sha`: `(the test job ran, its install's log)`.
type Run<'a> = dyn FnMut(&mut Simulator, &str) -> (bool, String) + 'a;

fn assert_groups_change_reruns_and_misses_the_cache(
    provider: &str,
    image: &str,
    new_simulator: &dyn Fn(&FixtureRepo) -> Simulator,
    run: &mut Run,
) {
    for (env, params, new_env, new_params, prints, file) in CHANGES {
        let repo = files(provider, image, params);
        repo.write(JOB, &job_with(image, env, params)).generate();
        let mut sim = new_simulator(&repo);
        let first = repo.commit("initial");
        let (ran, log) = run(&mut sim, &first);
        assert!(ran && !log.contains("gems restored"), "{log}");

        // A lib change reruns the job with the same groups: the gems come from the cache.
        repo.write("lib/app.rb", "module App; VERSION = 1; end\n");
        let changed = repo.commit("change lib");
        let (ran, log) = run(&mut sim, &changed);
        assert!(ran && log.contains("gems restored"), "{log}");

        if let Some((path, contents)) = file {
            repo.write(path, contents);
        }
        repo.write(JOB, &job_with(image, new_env, new_params))
            .generate();
        let regrouped = repo.commit("change the groups");
        let (ran, log) = run(&mut sim, &regrouped);
        let change = format!("{new_env}{new_params}{file:?}");
        assert!(ran, "{provider}: {change} must rerun the job");
        assert!(log.contains(prints), "{provider}: {log}");
        assert!(
            !log.contains("gems restored"),
            "{provider}: gems installed for other groups must not be restored after \
             {change}\n{log}"
        );
    }
}

#[test]
fn github_changing_the_groups_reruns_the_job_and_misses_the_gem_cache() {
    assert_groups_change_reruns_and_misses_the_cache(
        "github",
        "ubuntu-latest",
        &github_simulator,
        &mut |sim, sha| {
            let run = sim.run(WORKFLOW, &push(sha)).unwrap();
            let log = if installed(&run) {
                run.job("test").step(INSTALL).log.clone()
            } else {
                String::new()
            };
            (tests_ran(&run), log)
        },
    );
}

#[test]
fn circleci_changing_the_groups_reruns_the_job_and_misses_the_gem_cache() {
    assert_groups_change_reruns_and_misses_the_cache(
        "circleci",
        "cimg/ruby:3.4.1",
        &|repo| {
            let mut sim = simulator(repo);
            fakes(&mut sim, "3.4.1");
            sim
        },
        &mut |sim, sha| {
            let report = circleci_run(sim, sha);
            let ran = report.ran("test");
            (
                ran,
                if ran {
                    install_log(&report)
                } else {
                    String::new()
                },
            )
        },
    );
}
