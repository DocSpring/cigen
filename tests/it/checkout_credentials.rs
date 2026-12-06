//! Every checkout cigen generates on GitHub drops the job's token after checking out
//! (`persist-credentials: false`), unless the job's `checkout:` keeps it: `actions/checkout`
//! otherwise leaves it in `.git/config` for every later step, and security linters such as
//! zizmor flag the workflow (`artipacked`).

use serde_yaml::Value;
use std::path::Path;

/// The generated checkouts in every committed fixture workflow, as (file, job, its options).
fn generated_checkouts() -> Vec<(String, String, serde_yaml::Mapping)> {
    let mut found = Vec::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("integration_tests");
    for fixture in std::fs::read_dir(&root).unwrap() {
        let workflows = fixture.unwrap().path().join(".github/workflows");
        let Ok(files) = std::fs::read_dir(&workflows) else {
            continue;
        };
        for file in files {
            let path = file.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let workflow: Value = serde_yaml::from_str(&text).unwrap();
            let Some(jobs) = workflow.get("jobs").and_then(Value::as_mapping) else {
                continue;
            };
            for (name, job) in jobs {
                let steps = job.get("steps").and_then(Value::as_sequence);
                for step in steps.into_iter().flatten() {
                    if step.get("name").and_then(Value::as_str) != Some("Checkout repository") {
                        continue;
                    }
                    let with = step
                        .get("with")
                        .and_then(Value::as_mapping)
                        .cloned()
                        .unwrap_or_default();
                    found.push((
                        path.strip_prefix(&root).unwrap().display().to_string(),
                        name.as_str().unwrap_or_default().to_string(),
                        with,
                    ));
                }
            }
        }
    }
    found
}

#[test]
fn every_generated_checkout_drops_the_token_unless_its_job_keeps_it() {
    let checkouts = generated_checkouts();
    assert!(
        checkouts.iter().any(|(_, job, _)| job == "cigen_plan"),
        "no planner checkout among {} checkouts",
        checkouts.len()
    );
    for (file, job, with) in &checkouts {
        assert!(
            with.contains_key("persist-credentials"),
            "{file}: job `{job}`'s checkout keeps the token: {with:?}"
        );
    }
}
