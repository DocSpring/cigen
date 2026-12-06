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
        .filter_map(|(spec, tag)| match hashed.get(spec) {
            None => Some(format!(
                "::warning title=cigen hash::the planner's Node release for `{spec}` ({tag}) matches no Node version of this job"
            )),
            Some(release) if tag.trim_start_matches('v') != release => Some(format!(
                "::warning title=cigen hash::the planner's Node release for `{spec}` ({tag}) isn't a release `{spec}` takes in, so this job resolved it to v{release} itself"
            )),
            Some(_) => None,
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

/// Why a job's hash can differ from its plan's without a bug: what it resolved again.
pub(super) struct Moved<'a> {
    /// Image references by tag, whose digests it resolved again
    pub image_tags: &'a [String],
    /// Whether it fetched a Rust channel the plan didn't hand it
    pub rust_channel: bool,
    /// Whether it resolved an action's tag or branch the plan didn't hand it
    pub action_ref: bool,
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
mod tests {
    const NONE: Moved<'static> = Moved {
        image_tags: &[],
        rust_channel: false,
        action_ref: false,
    };

    use super::{
        Moved, expect_warning, planned_action_refs, planned_release_warnings, planned_rust_channels,
    };

    #[test]
    fn a_planned_release_the_job_didnt_hash_warns() {
        let planned = [
            ("22".to_string(), "v21.0.0".to_string()),
            ("23".to_string(), "v23.1.0".to_string()),
            ("20".to_string(), "v20.18.1".to_string()),
        ]
        .into();
        let hashed = [
            ("22".to_string(), "22.12.0".to_string()),
            ("20".to_string(), "20.18.1".to_string()),
        ]
        .into();
        let warnings = planned_release_warnings(&planned, &hashed);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(
            warnings[0].contains("`22` (v21.0.0) isn't a release `22` takes in"),
            "{warnings:?}"
        );
        assert!(
            warnings[1].contains("`23` (v23.1.0) matches no Node version"),
            "{warnings:?}"
        );
    }

    #[test]
    fn only_a_different_planned_hash_warns() {
        assert_eq!(expect_warning("test", None, "abc", &NONE), None);
        assert_eq!(
            expect_warning("test", Some(""), "abc", &NONE),
            None,
            "no plan"
        );
        assert_eq!(expect_warning("test", Some("abc"), "abc", &NONE), None);
        let warning = expect_warning("test", Some("def"), "abc", &NONE).unwrap();
        assert!(warning.starts_with("::warning title="), "{warning}");
        assert!(warning.contains("job `test` hashed to abc"), "{warning}");
        assert!(warning.contains("planner computed def"), "{warning}");
        assert!(warning.contains("This is a cigen bug"), "{warning}");
    }

    #[test]
    fn a_job_the_planner_didnt_plan_says_why_and_blames_nothing_else() {
        let moved = Moved {
            image_tags: &["rust:latest".to_string()],
            rust_channel: true,
        };
        let notice = |expect: &str| expect_warning("test", Some(expect), "abc", &moved).unwrap();
        assert_eq!(
            notice("unplanned-cant-hash-12-345"),
            "::notice title=cigen ran a job the planner didn't plan::job `test` ran because the \
             planner didn't plan it: it couldn't hash the job (the planner's log says why). If \
             it passes, it records under abc."
        );
        assert_eq!(
            notice("unplanned-4821"),
            "::notice title=cigen ran a job the planner didn't plan::job `test` ran because the \
             planner didn't plan it: it gave no reason. If it passes, it records under abc."
        );
    }

    #[test]
    fn a_job_in_an_image_tag_says_the_tag_may_have_moved() {
        let tags = ["rust:latest".to_string()];
        let moved = Moved {
            image_tags: &tags,
            rust_channel: false,
            action_ref: false,
        };
        let warning = expect_warning("test", Some("def"), "abc", &moved).unwrap();
        assert!(
            warning.contains("Its image tags (rust:latest) may have moved"),
            "{warning}"
        );
        assert!(warning.contains("records its pass under abc"), "{warning}");
    }

    #[test]
    fn a_rust_channel_the_job_resolved_itself_isnt_called_a_bug() {
        let moved = Moved {
            image_tags: &[],
            rust_channel: true,
            action_ref: false,
        };
        let warning = expect_warning("test", Some("def"), "abc", &moved).unwrap();
        assert!(
            warning.contains("A Rust channel it resolved itself (the plan didn't hand it one) may have had a release since the plan"),
            "{warning}"
        );
        assert!(!warning.contains(". This is a cigen bug"), "{warning}");
    }

    #[test]
    fn planned_rust_channels_keep_only_checksums() {
        let good = "a".repeat(64);
        let json = format!(r#"{{"stable":"{good}","nightly":"nope"}}"#);
        let channels = planned_rust_channels(Some(&json));
        assert_eq!(channels.len(), 1, "{channels:?}");
        assert_eq!(channels["stable"], good);
        let upper = planned_rust_channels(Some(&format!(r#"{{"stable":"{}"}}"#, "A".repeat(64))));
        assert_eq!(upper["stable"], good, "a checksum is hashed lowercased");
        assert!(planned_rust_channels(Some("[1]")).is_empty());
        assert!(planned_rust_channels(Some("")).is_empty());
        assert!(planned_rust_channels(None).is_empty());
    }

    #[test]
    fn an_action_ref_the_job_resolved_itself_isnt_called_a_bug() {
        let moved = Moved {
            image_tags: &[],
            rust_channel: false,
            action_ref: true,
        };
        let warning = expect_warning("test", Some("def"), "abc", &moved).unwrap();
        assert!(
            warning.contains("An action's tag or branch it resolved itself (the plan didn't hand it one) may have moved since the plan"),
            "{warning}"
        );
        assert!(!warning.contains(". This is a cigen bug"), "{warning}");
    }

    #[test]
    fn planned_action_refs_keep_only_full_commits() {
        let good = "a".repeat(40);
        let json = format!(
            r#"{{"a/b@v1":"{}","a/b@v2":"abc1234","a/c@main":" {good} "}}"#,
            good.to_uppercase()
        );
        let refs = planned_action_refs(Some(&json));
        assert_eq!(refs.len(), 2, "{refs:?}");
        assert_eq!(refs["a/b@v1"], good);
        assert_eq!(refs["a/c@main"], good);
        assert!(planned_action_refs(Some("[1]")).is_empty());
        assert!(planned_action_refs(Some("")).is_empty());
        assert!(planned_action_refs(None).is_empty());
    }
}
