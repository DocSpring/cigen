//! The fixture histories the replay tests share: a config of jobs with `src/**` inputs, and
//! commits that change only the README after the first, so such a job could skip on each.

use super::fixture_repo::FixtureRepo;

pub const DAY: i64 = 86_400;
pub const START: i64 = 1_767_225_600; // 2026-01-01

/// Each test job's image, pinned by digest: replay counts a job on an image tag as running
/// on every commit.
pub const IMAGE: &str =
    "image: 'rust:latest@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'";

/// Three commits: c1 adds everything, c2 and c3 change only the README, so every job with
/// `src/**` inputs could skip on c2 and c3.
pub fn history(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/lib.rs", "v1")
        .write("README.md", "v1");
    repo.commit_at("c1", START);
    repo.write("README.md", "v2");
    repo.commit_at("c2", START + DAY);
    repo.write("README.md", "v3");
    repo.commit_at("c3", START + 2 * DAY);
    repo
}

pub fn job(id: &str, extra: &str) -> String {
    format!(
        "      {id}:\n        {IMAGE}\n        inputs: ['src/**']\n{extra}        steps:\n          - run: cargo test\n"
    )
}

pub fn config(provider: &str, workflow_github: &str, jobs: &str) -> String {
    format!("provider: {provider}\nworkflows:\n  ci:\n{workflow_github}    jobs:\n{jobs}")
}

/// Five commits: c1 adds everything, c2 to c5 change only the README.
pub fn five_commits(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/lib.rs", "v1")
        .write("README.md", "v1");
    repo.commit_at("c1", START);
    for n in 2..=5 {
        repo.write("README.md", &format!("v{n}"));
        repo.commit_at(&format!("c{n}"), START + n * DAY);
    }
    repo
}

pub fn install_job_config(jobs: &str) -> String {
    config("github", "", jobs).replace(
        "workflows:",
        "cigen_install:\n  job: build_cigen\nworkflows:",
    )
}
