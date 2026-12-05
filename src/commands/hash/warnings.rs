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

/// The `::warning::` annotation for a job whose hash differs from the planner's, if it does.
/// The job records under its own hash either way, so a planner bug can't record a wrong pass.
/// A job that runs in an image by tag resolved its digest again, and the tag may have moved
/// since the plan: that's no bug.
pub(super) fn expect_warning(
    job_id: &str,
    expect: Option<&str>,
    hash: &str,
    image_tags: &[String],
) -> Option<String> {
    let expect = expect.filter(|expect| !expect.is_empty())?;
    (expect != hash).then(|| {
        let why = if image_tags.is_empty() {
            "This is a cigen bug: please report it.".to_string()
        } else {
            format!(
                "Its image tags ({}) may have moved to a new image since the plan; if none did, \
                 this is a cigen bug: please report it.",
                image_tags.join(", ")
            )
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
    use super::{expect_warning, planned_release_warnings};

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
        assert_eq!(expect_warning("test", None, "abc", &[]), None);
        assert_eq!(
            expect_warning("test", Some(""), "abc", &[]),
            None,
            "no plan"
        );
        assert_eq!(expect_warning("test", Some("abc"), "abc", &[]), None);
        let warning = expect_warning("test", Some("def"), "abc", &[]).unwrap();
        assert!(warning.starts_with("::warning title="), "{warning}");
        assert!(warning.contains("job `test` hashed to abc"), "{warning}");
        assert!(warning.contains("planner computed def"), "{warning}");
        assert!(warning.contains("This is a cigen bug"), "{warning}");
    }

    #[test]
    fn a_job_in_an_image_tag_says_the_tag_may_have_moved() {
        let tags = ["rust:latest".to_string()];
        let warning = expect_warning("test", Some("def"), "abc", &tags).unwrap();
        assert!(
            warning.contains("Its image tags (rust:latest) may have moved"),
            "{warning}"
        );
        assert!(warning.contains("records its pass under abc"), "{warning}");
    }
}
