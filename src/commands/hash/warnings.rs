//! The warnings `cigen hash` prints about what a planner passed it: Node releases it didn't
//! take, and a hash that differs from the plan's.
use std::collections::BTreeMap;

/// `--node-releases`: a JSON object of loose version → release tag. Anything else is ignored
/// with a warning: the job resolves its versions itself, and its hash then differs from the
/// plan's only if a release was published since.
pub(super) fn planned_node_releases(json: Option<&str>) -> BTreeMap<String, String> {
    let Some(json) = json.map(str::trim).filter(|json| !json.is_empty()) else {
        return BTreeMap::new();
    };
    serde_json::from_str(json).unwrap_or_else(|error| {
        println!(
            "::warning title=cigen hash::the planner's Node releases aren't valid JSON ({error}), so this job resolves its own"
        );
        BTreeMap::new()
    })
}

/// A warning for each planned release the job didn't hash: a version the job doesn't have, or a
/// tag its version doesn't take in (the job resolved that version itself).
pub(super) fn planned_release_warnings(
    planned: &BTreeMap<String, String>,
    hashed: &BTreeMap<String, String>,
) -> Vec<String> {
    planned
        .iter()
        .filter_map(|(key, tag)| {
            // Python's, uv's, Go's and Temurin's are keyed by toolchain (`python:3.12`), Node's by version alone.
            let (tool, spec, v) = match key.split_once(':') {
                Some(("python", spec)) => ("Python", spec, ""),
                Some(("uv", spec)) => ("uv", spec, ""),
                Some(("go", spec)) => ("Go", spec, ""),
                Some(("temurin", spec)) => ("Temurin", spec, ""),
                _ => ("Node", key.as_str(), "v"),
            };
            match hashed.get(key) {
                None => Some(format!(
                    "::warning title=cigen hash::the planner's {tool} release for `{spec}` ({tag}) matches no {tool} version of this job"
                )),
                Some(release) if tag.trim_start_matches('v') != release => Some(format!(
                    "::warning title=cigen hash::the planner's {tool} release for `{spec}` ({tag}) isn't a release `{spec}` takes in, so this job resolved it to {v}{release} itself"
                )),
                Some(_) => None,
            }
        })
        .collect()
}

/// `CIGEN_RUST_CHANNELS`: a JSON object of Rust channel → the sha256 its plan resolved. An
/// entry that isn't a checksum is left out with a warning, and the job resolves that channel
/// itself; anything else that isn't such an object is ignored with a warning.
pub(super) fn planned_rust_channels(json: Option<&str>) -> BTreeMap<String, String> {
    let Some(json) = json.map(str::trim).filter(|json| !json.is_empty()) else {
        return BTreeMap::new();
    };
    let channels: BTreeMap<String, String> = match serde_json::from_str(json) {
        Ok(channels) => channels,
        Err(error) => {
            println!(
                "::warning title=cigen hash::the planner's Rust channels aren't valid JSON ({error}), so this job resolves its own"
            );
            return BTreeMap::new();
        }
    };
    channels
        .into_iter()
        .map(|(channel, checksum)| (channel, checksum.trim().to_ascii_lowercase()))
        .filter(|(channel, checksum)| {
            let valid = cigen::hashing::floating::is_checksum(checksum);
            if !valid {
                println!(
                    "::warning title=cigen hash::the planner's checksum for Rust channel `{channel}` ({checksum}) isn't a sha256, so this job resolves the channel itself"
                );
            }
            valid
        })
        .collect()
}

/// `CIGEN_ACTION_REFS`: a JSON object of action ref (`owner/repo@ref`) → the commit its plan
/// resolved. An entry that isn't a full commit is left out with a warning, and the job resolves
/// that ref itself; anything else that isn't such an object is ignored with a warning.
pub(super) fn planned_action_refs(json: Option<&str>) -> BTreeMap<String, String> {
    let Some(json) = json.map(str::trim).filter(|json| !json.is_empty()) else {
        return BTreeMap::new();
    };
    let refs: BTreeMap<String, String> = match serde_json::from_str(json) {
        Ok(refs) => refs,
        Err(error) => {
            println!(
                "::warning title=cigen hash::the planner's action refs aren't valid JSON ({error}), so this job resolves its own"
            );
            return BTreeMap::new();
        }
    };
    refs.into_iter()
        .map(|(key, commit)| (key, commit.trim().to_ascii_lowercase()))
        .filter(|(key, commit)| {
            let valid = cigen::hashing::floating::is_action_commit(commit);
            if !valid {
                println!(
                    "::warning title=cigen hash::the planner's commit for action `{key}` ({commit}) isn't a full commit SHA, so this job resolves the ref itself"
                );
            }
            valid
        })
        .collect()
}

/// `CIGEN_COMMAND_OUTPUTS`: a JSON object of command text → what its plan's run printed (its
/// digest, or why it failed). Anything else is ignored with a warning: the job runs its
/// commands itself.
pub(super) fn planned_command_outputs(
    json: Option<&str>,
) -> BTreeMap<String, cigen::hashing::command::Handed> {
    let Some(json) = json.map(str::trim).filter(|json| !json.is_empty()) else {
        return BTreeMap::new();
    };
    serde_json::from_str(json).unwrap_or_else(|error| {
        println!(
            "::warning title=cigen hash::the planner's command outputs aren't valid JSON ({error}), so this job runs its commands itself"
        );
        BTreeMap::new()
    })
}

/// Why a job's hash can differ from its plan's without a bug: what it resolved again.
pub(super) struct Moved<'a> {
    /// Image references by tag, whose digests it resolved again
    pub image_tags: &'a [String],
    /// Whether it fetched a Rust channel the plan didn't hand it
    pub rust_channel: bool,
    /// Whether it resolved an action's tag or branch the plan didn't hand it
    pub action_ref: bool,
    /// Whether it ran a command input the plan didn't hand it the output of
    pub command: bool,
}

/// The `::warning::` annotation for a job whose hash differs from the planner's, if it does, or
/// the `::notice::` for one the planner didn't plan, saying why.
/// The job records under its own hash either way, so a planner bug can't record a wrong pass.
/// A job that runs in an image by tag resolved its digest again, and one that fetched a Rust
/// channel itself resolved its manifest again: either may have moved since the plan, which is
/// no bug.
pub(super) fn expect_warning(
    job_id: &str,
    expect: Option<&str>,
    hash: &str,
    moved: &Moved<'_>,
) -> Option<String> {
    let expect = expect.filter(|expect| !expect.is_empty())?;
    // The planner chose not to plan the job, which is no mismatch to explain.
    if let Some(why) = super::super::unplanned::reason_of(expect) {
        return Some(format!(
            "::notice title=cigen ran a job the planner didn't plan::job `{job_id}` ran because \
             the planner didn't plan it: {why}. If it passes, it records under {hash}."
        ));
    }
    (expect != hash).then(|| {
        let mut reasons = Vec::new();
        if !moved.image_tags.is_empty() {
            reasons.push(format!(
                "its image tags ({}) may have moved to a new image",
                moved.image_tags.join(", ")
            ));
        }
        if moved.action_ref {
            reasons.push(
                "an action's tag or branch it resolved itself (the plan didn't hand it one) may have moved"
                    .to_string(),
            );
        }
        if moved.command {
            reasons.push(
                "a command input it ran itself (the plan didn't hand it the output) may have printed something else"
                    .to_string(),
            );
        }
        if moved.rust_channel {
            reasons.push(
                "a Rust channel it resolved itself (the plan didn't hand it one) may have had a release"
                    .to_string(),
            );
        }
        let why = if reasons.is_empty() {
            "This is a cigen bug: please report it.".to_string()
        } else {
            let mut reasons = reasons.join(", and ");
            reasons[..1].make_ascii_uppercase();
            format!("{reasons} since the plan; if none did, this is a cigen bug: please report it.")
        };
        format!(
            "::warning title=cigen hash differs from the plan::job `{job_id}` hashed to {hash}, \
             but the planner computed {expect}. {why} The job ran, and records its pass under \
             {hash}."
        )
    })
}

#[cfg(test)]
mod tests;
