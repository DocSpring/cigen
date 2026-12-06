//! The `playwright` module end to end: a job that uses it installs nothing when it skips, and
//! reruns when a file the module contributes or its parameters change. The `.deb` cache's
//! scenarios are in `module_playwright_debs.rs`.

use crate::support;

use support::playwright::{
    BROWSERS_STEP, DEPS_STEP, deps_log, playwright_fixture, playwright_simulator,
};
use support::skip::{WORKFLOW, push, tests_ran};

#[test]
fn the_module_installs_only_when_the_job_runs() {
    let repo = playwright_fixture("");
    let mut sim = playwright_simulator(&repo);
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first));
    assert!(
        deps_log(&first, "test").contains("downloaded libnss3"),
        "{first}"
    );
    let browsers = &first.job("test").step(BROWSERS_STEP).log;
    assert!(
        browsers.contains("pnpm exec playwright install chromium"),
        "{first}"
    );

    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!tests_ran(&second));
    let job = second.job("test");
    assert!(
        !job.ran(DEPS_STEP) && !job.ran(BROWSERS_STEP),
        "a skipped job installs nothing\n{second}"
    );
}

#[test]
fn changing_a_file_the_module_contributes_reruns_the_job() {
    // None of these is in the job's `inputs`.
    for (path, contents) in [
        ("playwright.config.ts", "export default { retries: 2 };\n"),
        (
            "pnpm-lock.yaml",
            "lockfileVersion: '9.0'\n# @playwright/test@1.50.0\n",
        ),
        (
            "package.json",
            "{\"packageManager\": \"pnpm@9.15.0\", \"devDependencies\": {\"@playwright/test\": \"1.50.0\"}}\n",
        ),
    ] {
        let repo = playwright_fixture("");
        let mut sim = playwright_simulator(&repo);
        let sha = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

        repo.write(path, contents);
        let changed = repo.commit(&format!("change {path}"));
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(
            tests_ran(&run),
            "changing {path} should rerun the job\n{run}"
        );
    }
}

#[test]
fn changing_the_modules_parameters_reruns_the_job() {
    let repo = playwright_fixture("");
    let mut sim = playwright_simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    for params in ["browsers: [chromium, firefox]", "deb_cache: false"] {
        let repo_params = playwright_fixture(params);
        let mut sim = playwright_simulator(&repo_params);
        let base = repo_params.commit("initial");
        let first = sim.run(WORKFLOW, &push(&base)).unwrap();
        assert!(tests_ran(&first), "{params}\n{first}");
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&base)).unwrap()));
    }

    // The same repository, with only the parameters changed, reruns.
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        "modules:\n  - node\n  - playwright: { browsers: [firefox] }\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: pnpm exec playwright test\n",
    )
    .generate();
    let changed = repo.commit("install firefox instead");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(tests_ran(&run), "{run}");
    let browsers = &run.job("test").step(BROWSERS_STEP).log;
    assert!(
        browsers.contains("pnpm exec playwright install firefox"),
        "{run}"
    );
}
