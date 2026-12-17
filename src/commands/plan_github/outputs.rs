//! What a GitHub planner step writes: its outputs, and the plan as a table in the step summary.

use super::decide::{Decision, Lookups};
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

/// The command inputs the plan ran (#242), one line each (the command, its exit status, its
/// output's SHA-256 and length, how long it took; never the output), in the step summary and on
/// stdout. Nothing when it ran none.
pub(super) fn summarize_commands(lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let mut list = String::new();
    for line in lines {
        let _ = writeln!(list, "- {line}");
    }
    print!("Command inputs:\n{list}");
    if let Ok(path) = std::env::var("GITHUB_STEP_SUMMARY") {
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| {
                file.write_all(format!("### cigen plan: command inputs\n\n{list}\n").as_bytes())
            });
        if let Err(error) = written {
            println!("::warning title=cigen plan::can't write the step summary: {error}");
        }
    }
}

/// The releases the plan hashed, as the job's hash step takes them: Node's as tags (`v22.12.0`),
/// keyed by version alone. Python's, uv's, Go's, Temurin's and cargo tools' (`python:3.12`) stay
/// exactly as hashed: a job takes a planned release that its version takes in and hashes it as
/// given, so `v3.12.8` gave every Python job a hash other than the plan's, and it never skipped.
fn release_tags(releases: &BTreeMap<String, String>) -> BTreeMap<&String, String> {
    releases
        .iter()
        .map(|(key, release)| {
            let tag = if key.contains(':') {
                release.clone()
            } else {
                format!("v{release}")
            };
            (key, tag)
        })
        .collect()
}

/// What the plan hands the job `name` besides its hash, as outputs its hash step reads: the
/// Node releases it hashed (the job installs them too), the Rust manifests and action commits
/// it resolved, which the job hashes without fetching them, and what its command inputs printed
/// (their digests, and the output of those with `name:`), which it hashes without running them.
pub(super) fn handed(name: &str, job_hash: &JobHash) -> Vec<(String, String)> {
    [
        (
            "node_releases",
            json(&release_tags(&job_hash.node_releases)),
        ),
        ("rust_channels", json(&job_hash.rust_channels)),
        ("action_refs", json(&job_hash.action_refs)),
        ("command_outputs", json(&job_hash.command_outputs)),
    ]
    .into_iter()
    .filter_map(|(output, value)| value.map(|value| (format!("{output}_{name}"), value)))
    .collect()
}

/// `map` as JSON, or `None` when it's empty.
fn json<K: serde::Serialize, V: serde::Serialize>(map: &BTreeMap<K, V>) -> Option<String> {
    (!map.is_empty()).then(|| serde_json::to_string(map).expect("a map of strings serializes"))
}

/// What `--github-decide` writes: `plan_<job>=run|skip` for each planned job, `plans`, every
/// plan as one JSON object (`{"<job>":"run"}`, which the gate reads), `queued_<job>` for
/// each that skips on the merge group's pass alone (the gate records `main`'s pass for it), and
/// `passed_sha_<job>` for each skipped job with a stand-in whose passing commit is known
/// (`passed.rs`).
pub(super) fn decided(
    plan: &BTreeMap<String, Decision>,
    lookups: &Lookups,
    stand_ins: &[String],
) -> Vec<(String, String)> {
    let mut outputs: Vec<(String, String)> = plan
        .iter()
        .map(|(job, decision)| {
            let value = if decision.skip { "skip" } else { "run" };
            (format!("plan_{job}"), value.to_string())
        })
        .collect();
    let plans: BTreeMap<&String, &str> = plan
        .iter()
        .map(|(job, decision)| (job, if decision.skip { "skip" } else { "run" }))
        .collect();
    outputs.push((
        "plans".to_string(),
        serde_json::to_string(&plans).expect("a map of strings serializes"),
    ));
    outputs.extend(
        plan.iter()
            .filter(|(job, decision)| {
                decision.skip
                    && lookups.queued.contains_key(*job)
                    && lookups.planned.get(*job).map(String::as_str) != Some("true")
            })
            .map(|(job, _)| (format!("queued_{job}"), "true".to_string())),
    );
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let this_commit = std::env::var("GITHUB_SHA").unwrap_or_default();
    outputs.extend(super::passed::outputs(
        plan,
        lookups,
        stand_ins,
        home.as_deref(),
        &this_commit,
    ));
    outputs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_nodes_releases_are_handed_on_as_tags() {
        let releases = BTreeMap::from([
            ("22".to_string(), "22.12.0".to_string()),
            ("python:3.11".to_string(), "3.11.18".to_string()),
            ("uv:0.9".to_string(), "0.9.3".to_string()),
        ]);
        let tags = release_tags(&releases);
        let tag = |key: &str| tags[&key.to_string()].as_str();
        assert_eq!(tag("22"), "v22.12.0");
        assert_eq!(tag("python:3.11"), "3.11.18");
        assert_eq!(tag("uv:0.9"), "0.9.3");
    }
}
