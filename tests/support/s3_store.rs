//! Helpers for the S3 pass store's scenarios: the planner fixture (`support::planner`) generated
//! with `pass_store: { s3 }` pointing at a fake S3 (`crates/s3fake`), and a simulator whose
//! repository secrets hold the read-only key and whose `cigen-pass-write` environment, limited to
//! `main` as its deployment branches, holds the write key.

use super::fixture_repo::FixtureRepo;
use super::planner::fixture_with_top;
use super::skip::simulator;
use cigen_mockci::Simulator;
use cigen_s3fake::{BUCKET, FakeS3, READ, REGION, WRITE};

pub const PREFIX: &str = "ci/";
pub const ENVIRONMENT: &str = "cigen-pass-write";
pub const REPOSITORY_ID: u64 = 42;

/// Every trigger the scenarios fire.
pub const ON: &str = "        push: {}\n        pull_request: {}\n        pull_request_target: {}\n        workflow_dispatch: {}\n        schedule: [{ cron: '0 0 * * *' }]\n";

/// `pass_store:` for the fake S3, with `extra` lines under `s3:`.
pub fn store_config(s3: &FakeS3, extra: &str) -> String {
    format!(
        "pass_store:\n  s3:\n    bucket: {BUCKET}\n    region: {REGION}\n    endpoint: {}\n    prefix: {PREFIX}\n{extra}",
        s3.endpoint()
    )
}

/// A fake S3, the planner fixture using it, and a simulator with its keys.
pub fn setup() -> (FixtureRepo, FakeS3, Simulator) {
    let s3 = FakeS3::start().expect("start the fake S3");
    let repo = fixture_with_top(&store_config(&s3, ""), "", ON, "");
    let sim = keyed_simulator(&repo);
    (repo, s3, sim)
}

pub fn keyed_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.secret("CIGEN_S3_ACCESS_KEY_ID", READ.0)
        .secret("CIGEN_S3_SECRET_ACCESS_KEY", READ.1)
        .environment_secret(ENVIRONMENT, "CIGEN_S3_ACCESS_KEY_ID", WRITE.0)
        .environment_secret(ENVIRONMENT, "CIGEN_S3_SECRET_ACCESS_KEY", WRITE.1)
        .environment_branches(ENVIRONMENT, &["main"])
        .repository_ids(REPOSITORY_ID, 7);
    sim
}

/// The jobs with a pass in the bucket, sorted: each object's key is
/// `<prefix><repository>/cigen/<scheme>/<generation>/<job>/<hash>`.
pub fn recorded(s3: &FakeS3) -> Vec<String> {
    let mut jobs: Vec<String> = s3
        .objects()
        .keys()
        .map(|key| {
            let rest = key.strip_prefix(PREFIX).expect("under the prefix");
            rest.split('/').nth(4).expect("a pass key").to_string()
        })
        .collect();
    jobs.sort();
    jobs.dedup();
    jobs
}

/// The object key holding `job`'s pass.
pub fn object_of(s3: &FakeS3, job: &str) -> String {
    s3.objects()
        .keys()
        .find(|key| key.split('/').nth(5) == Some(job))
        .unwrap_or_else(|| panic!("no pass for `{job}`"))
        .clone()
}
