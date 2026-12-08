//! Fast defaults, PR 1, end to end: in mockci (GitHub Actions, the checkout guard on), the job
//! hashes its inputs from the index by git object ID. A commit that changes nothing it reads
//! skips; each change to what it reads (the content, the mode, the eol attribute that decides
//! the checkout's bytes) runs it.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push, simulator};

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
                      image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
                      - run: { name: Run tests, command: cat src/a.txt }\n";

/// A commit's change to the repository.
type Change = Box<dyn Fn(&FixtureRepo)>;

#[test]
fn each_change_to_what_the_job_reads_runs_it() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/a.txt", "aaaa\n")
        .generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(run.job("test").ran(TEST_STEP), "{run}");

    repo.write("README.md", "unrelated\n");
    let sha = repo.commit("unrelated");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        run.job("test").ran(SKIP_STEP),
        "an unrelated change skips\n{run}"
    );

    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut changes: Vec<(&str, Change)> = vec![
        (
            "content",
            Box::new(|repo| {
                repo.write("src/a.txt", "bbbb\n");
            }),
        ),
        (
            "eol attribute",
            Box::new(|repo| {
                repo.write(".gitattributes", "*.txt text eol=crlf\n");
            }),
        ),
    ];
    #[cfg(unix)]
    changes.push((
        "mode",
        Box::new(|repo| {
            use std::os::unix::fs::PermissionsExt;
            let path = repo.path().join("src/a.txt");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }),
    ));
    for (what, change) in changes {
        change(&repo);
        let sha = repo.commit(what);
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        let job = run.job("test");
        assert!(
            job.ran(TEST_STEP),
            "a change to the {what} runs the job\n{run}"
        );
        assert!(!job.ran(SKIP_STEP), "{what}\n{run}");
    }
}
