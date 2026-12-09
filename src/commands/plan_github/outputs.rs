//! What a GitHub planner step writes: its outputs, and the plan as a table in the step summary.

use super::decide::Decision;
use anyhow::{Context, Result};
use cigen::hashing::JobHash;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;

/// The plan as a table in the step summary, and on stdout. A skipped job's stand-in
/// (`when_skipped:`, among `stand_ins`) is named where it runs in the job's place.
pub(super) fn summarize(plan: &BTreeMap<String, Decision>, stand_ins: &[String]) {
    let mut table = String::from("| Job | Plan | Why |\n| --- | --- | --- |\n");
    for (job, decision) in plan {
        let verdict = match (decision.skip, stand_ins.contains(job)) {
            (false, _) => "run".to_string(),
            (true, false) => "skip".to_string(),
            (true, true) => format!(
                "skip (`{}{job}` runs in its place)",
                cigen::planning::STAND_IN_PREFIX
            ),
        };
        let _ = writeln!(table, "| `{job}` | {verdict} | {} |", decision.reason);
    }
    print!("{table}");
    if let Ok(path) = std::env::var("GITHUB_STEP_SUMMARY") {
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| file.write_all(format!("### cigen plan\n\n{table}").as_bytes()));
        if let Err(error) = written {
            println!("::warning title=cigen plan::can't write the step summary: {error}");
        }
    }
}

/// Writes every output in one write, so a planner that dies part-way leaves none (and every job
/// runs) rather than some.
pub(super) fn write_outputs(outputs: &[(String, String)]) -> Result<()> {
    let text: String = outputs
        .iter()
        .map(|(name, value)| format!("{name}={value}\n"))
        .collect();
    match std::env::var("GITHUB_OUTPUT") {
        Ok(path) => std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .with_context(|| format!("writing $GITHUB_OUTPUT ({path})")),
        Err(_) => {
            print!("{text}");
            Ok(())
        }
    }
}

/// What the plan hands the job `name` besides its hash, as outputs its hash step reads: the
/// Node releases it hashed (the job installs them too), and the Rust manifests and action
/// commits it resolved, which the job hashes without fetching them.
pub(super) fn handed(name: &str, job_hash: &JobHash) -> Vec<(String, String)> {
    let tags: BTreeMap<&String, String> = job_hash
        .node_releases
        .iter()
        .map(|(spec, release)| (spec, format!("v{release}")))
        .collect();
    [
        ("node_releases", json(&tags)),
        ("rust_channels", json(&job_hash.rust_channels)),
        ("action_refs", json(&job_hash.action_refs)),
    ]
    .into_iter()
    .filter_map(|(output, value)| value.map(|value| (format!("{output}_{name}"), value)))
    .collect()
}

/// `map` as JSON, or `None` when it's empty.
fn json<K: serde::Serialize, V: serde::Serialize>(map: &BTreeMap<K, V>) -> Option<String> {
    (!map.is_empty()).then(|| serde_json::to_string(map).expect("a map of strings serializes"))
}
