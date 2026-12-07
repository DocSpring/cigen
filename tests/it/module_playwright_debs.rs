//! The `playwright` module's `.deb` cache end to end: only `main` writes it, other branches
//! read it, it follows the mirror, and jobs that install different browsers keep their own.

use crate::support;

use support::playwright::{
    SAVE_STEP, deb_cache_events, deps_log, playwright_fixture, playwright_simulator, pr,
};
use support::skip::{WORKFLOW, push, tests_ran};

#[test]
fn only_main_saves_the_deb_cache_and_other_branches_read_it() {
    let repo = playwright_fixture("");
    let mut sim = playwright_simulator(&repo);
    let base = repo.commit("initial");

    // A pull request before main has a cache downloads, and doesn't save.
    repo.switch("feature", true);
    repo.write("src/index.js", "export const one = 2;\n");
    let early = repo.commit("feature change");
    let run = sim.run(WORKFLOW, &pr(&early)).unwrap();
    assert!(tests_ran(&run));
    assert!(
        deps_log(&run, "test").contains("downloaded libnss3"),
        "{run}"
    );
    assert!(!run.job("test").ran(SAVE_STEP), "{run}");
    assert_eq!(deb_cache_events(&run, "test"), ["restore:miss"], "{run}");

    // Main downloads and saves.
    repo.switch("main", false);
    let run = sim.run(WORKFLOW, &push(&base)).unwrap();
    assert!(
        deps_log(&run, "test").contains("downloaded libnss3"),
        "{run}"
    );
    assert_eq!(
        deb_cache_events(&run, "test"),
        ["restore:miss", "save:saved"],
        "{run}"
    );

    // A pull request now reads main's packages and still saves nothing.
    repo.switch("feature", false);
    repo.write("src/index.js", "export const one = 3;\n");
    let later = repo.commit("another feature change");
    let run = sim.run(WORKFLOW, &pr(&later)).unwrap();
    assert!(deps_log(&run, "test").contains("reused libnss3"), "{run}");
    assert!(!run.job("test").ran(SAVE_STEP), "{run}");
    assert_eq!(deb_cache_events(&run, "test"), ["restore:partial"], "{run}");

    // Main with the same packages saves nothing new.
    repo.switch("main", false);
    repo.write("src/index.js", "export const one = 4;\n");
    let next = repo.commit("main change");
    let run = sim.run(WORKFLOW, &push(&next)).unwrap();
    assert!(deps_log(&run, "test").contains("reused libnss3"), "{run}");
    assert!(!run.job("test").ran(SAVE_STEP), "{run}");
    assert_eq!(deb_cache_events(&run, "test"), ["restore:partial"], "{run}");

    // The mirror moves on with Playwright unchanged: main saves the new set, and the next run
    // on main reuses it instead of downloading again.
    repo.write("debs.txt", "libnss3 3.99\n");
    repo.write("src/index.js", "export const one = 5;\n");
    let moved = repo.commit("the mirror moved");
    let run = sim.run(WORKFLOW, &push(&moved)).unwrap();
    assert!(
        deps_log(&run, "test").contains("downloaded libnss3 3.99"),
        "{run}"
    );
    assert_eq!(
        deb_cache_events(&run, "test"),
        ["restore:partial", "save:saved"],
        "{run}"
    );
    repo.write("src/index.js", "export const one = 6;\n");
    let after = repo.commit("main change");
    let run = sim.run(WORKFLOW, &push(&after)).unwrap();
    assert!(
        deps_log(&run, "test").contains("reused libnss3 3.99"),
        "{run}"
    );
    assert_eq!(deb_cache_events(&run, "test"), ["restore:partial"], "{run}");
}

#[test]
fn a_deb_for_a_package_not_installed_is_pruned_before_saving() {
    let repo = playwright_fixture("");
    let mut sim = playwright_simulator(&repo);
    let base = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&base)).unwrap()));

    // The mirror replaces 3.98 with 3.99: the restored 3.98 isn't installed, so it's pruned.
    repo.write("debs.txt", "libnss3 3.99\n");
    repo.write("src/index.js", "export const one = 2;\n");
    let moved = repo.commit("the mirror moved");
    let run = sim.run(WORKFLOW, &push(&moved)).unwrap();
    let listed = &run.job("test").step("Run tests").log;
    assert!(listed.contains("libnss3_3.99.deb"), "{run}");
    assert!(!listed.contains("libnss3_3.98.deb"), "{run}");
    assert!(!listed.contains("partial"), "{run}");
}

#[test]
fn jobs_with_different_browsers_keep_their_own_packages() {
    let repo = playwright_fixture("");
    repo.write(
        ".cigen/workflows/ci/jobs/webkit.yml",
        "modules:\n  - node\n  - playwright: { browsers: [webkit] }\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: pnpm exec playwright test\n",
    )
    .write("debs-webkit.txt", "libgstreamer 1.24\n")
    .generate();
    let mut sim = playwright_simulator(&repo);
    let base = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&base)).unwrap();
    for (job, package) in [("test", "libnss3"), ("webkit", "libgstreamer")] {
        assert!(
            deps_log(&run, job).contains(&format!("downloaded {package}")),
            "{run}"
        );
        assert_eq!(
            deb_cache_events(&run, job),
            ["restore:miss", "save:saved"],
            "{run}"
        );
    }

    // Each later run on main restores the job's own packages, whichever job saved last.
    for n in 2..=4 {
        repo.write("src/index.js", &format!("export const one = {n};\n"));
        let sha = repo.commit(&format!("main change {n}"));
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        for (job, package) in [("test", "libnss3"), ("webkit", "libgstreamer")] {
            assert!(
                deps_log(&run, job).contains(&format!("reused {package}")),
                "run {n}: {job} should reuse {package}\n{run}"
            );
            assert_eq!(deb_cache_events(&run, job), ["restore:partial"], "{run}");
        }
    }
}
