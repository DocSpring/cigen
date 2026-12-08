//! A producer's output that holds files the commit tracks: the dependent's checkout of the new
//! commit keeps its own copies. The tar holds only what git doesn't track, and the dependent
//! never overwrites a file its checkout has. A tracked file can change without changing the
//! producer's hash, so a tar from an earlier commit would otherwise put back the old one.

mod support;

use support::artifacts::ran;
use support::fixture_repo::FixtureRepo;
use support::planner::{change, green, run};
use support::skip::{push, simulator};

const CONFIG: &str = "provider: github
workflows:
  ci:
    skip: planner
    jobs:
      build:
        inputs: ['src/**']
        artifacts: [{ path: public }]
        steps:
          - run: { name: Build, command: 'mkdir -p public && cp src/app.txt public/app.js' }
      test:
        needs: [build]
        inputs: ['tests/**', 'public/**']
        steps:
          - run: { name: Run tests, command: 'echo robots=$(cat public/robots.txt) app=$(cat public/app.js)' }
";

#[test]
fn a_tracked_file_in_an_output_comes_from_the_dependents_own_commit() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/app.txt", "app one\n")
        .write("public/robots.txt", "robots v1\n")
        .write("tests/test.sh", "true\n")
        .generate();
    let mut sim = simulator(&repo);
    green(&run(&mut sim, &push(&repo.commit("initial"))));

    // `robots.txt` is `test`'s input, not `build`'s: `build` skips on its pass and `test` takes
    // its outputs from the cache entry that pass saved.
    let sha = change(&repo, "public/robots.txt", "robots v2\n");
    let report = run(&mut sim, &push(&sha));
    green(&report);
    assert_eq!(ran(&report), ["test"], "{report}");
    let log = &report.job("test").step("Run tests").log;
    assert!(log.contains("robots=robots v2 app=app one"), "{log}");
}
