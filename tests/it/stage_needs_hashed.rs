//! A stage that needs another stage makes every job in it need that stage's jobs, as generated
//! (`needs: [setup]`). The hash and the skip flow must see those needs too: a job hashes the jobs
//! it needs, so a change to a stage-needed job's inputs reruns it, in generated CI and in
//! `cigen replay`. Before, hashing read only `needs:` as written, and the job skipped.

use crate::support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::replay::{counts, report};

const DAY: i64 = 86_400;
const START: i64 = 1_767_225_600; // 2026-01-01

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/config.yml",
            "stages:\n  - name: pre\n  - name: post\n    needs: [pre]\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/pre/setup.yml",
            "image: ubuntu-latest\ninputs: ['setup/**']\nsteps:\n  - run: make setup\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/post/after.yml",
            "image: ubuntu-latest\ninputs: ['src/**']\nsteps:\n  - run: make after\n",
        )
        .write("setup/a", "v1")
        .write("src/a", "v1")
        .write("README.md", "v1");
    repo
}

fn hash(dir: &Path, job: &str) -> String {
    let output = support::cigen()
        .args(["hash", "--job", job])
        .current_dir(dir)
        .output()
        .expect("run cigen hash");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn a_change_to_a_stage_needed_job_reruns_the_job_after_it() {
    let repo = fixture();
    repo.commit("initial");
    let (setup, after) = (
        hash(repo.path(), "pre/setup"),
        hash(repo.path(), "post/after"),
    );
    repo.write("setup/a", "v2");
    repo.commit("change setup's input");
    assert_ne!(hash(repo.path(), "pre/setup"), setup);
    assert_ne!(
        hash(repo.path(), "post/after"),
        after,
        "post/after needs pre/setup through its stage"
    );
}

#[test]
fn replay_reruns_it_too() {
    let repo = fixture();
    repo.commit_at("c1", START);
    repo.write("setup/a", "v2");
    repo.commit_at("c2: setup's input", START + DAY);
    repo.write("README.md", "v2");
    repo.commit_at("c3", START + 2 * DAY);
    let report = report(repo.path(), &["--last", "3"], &[]);
    // c1 and c2 run; c3 changes nothing either job reads.
    assert_eq!(counts(&report, "post/after"), (2, 1), "{report}");
    assert_eq!(counts(&report, "pre/setup"), (2, 1), "{report}");
}
