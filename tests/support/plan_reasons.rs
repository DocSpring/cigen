//! `cigen plan --format json`'s verdict and reason for each job, for tests of what the planner
//! plans and why.

use super::fixture_repo::FixtureRepo;
use serde_json::Value as Json;

/// `cigen plan --format json`'s reason for each job of workflow `ci`.
pub fn reasons(repo: &FixtureRepo) -> Vec<(String, String, String)> {
    let output = super::cigen()
        .current_dir(repo.path())
        .args(["plan", "--format", "json", "--workflow", "ci"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let plan: Json = serde_json::from_slice(&output.stdout).unwrap();
    plan["workflows"][0]["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| {
            let text = |key: &str| job[key].as_str().unwrap_or_default().to_string();
            (text("id"), text("verdict"), text("reason"))
        })
        .collect()
}

pub fn reason_of(repo: &FixtureRepo, id: &str) -> (String, String) {
    reasons(repo)
        .into_iter()
        .find(|(job, _, _)| job == id)
        .map(|(_, verdict, reason)| (verdict, reason))
        .unwrap_or_else(|| panic!("no job `{id}` in the plan"))
}
