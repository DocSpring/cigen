//! The manifests the setup job's plan resolved each job's Rust channels to, handed to the job
//! through its `environment` in the config it continues with (`CIGEN_RUST_CHANNELS`), so the
//! job hashes them without fetching the channels. `cigen plan --hash-dir` writes them beside
//! the hashes, as `.rust-channels/<job>.json` (a generated job name never starts with `.`).
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// The directory under the hash directory that holds them.
pub(crate) const DIR: &str = ".rust-channels";

/// The variable the job's `cigen hash` reads them from.
const VARIABLE: &str = "CIGEN_RUST_CHANNELS";

/// Each job's channels as JSON, by job name, from `hash_dir`. Anything unreadable is left out:
/// that job resolves its channels itself.
pub(crate) fn read(hash_dir: &Path) -> BTreeMap<String, String> {
    let mut channels = BTreeMap::new();
    collect(&hash_dir.join(DIR), "", &mut channels);
    channels
}

fn collect(dir: &Path, prefix: &str, channels: &mut BTreeMap<String, String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if path.is_dir() {
            collect(&path, &format!("{prefix}{name}/"), channels);
        } else if let Some(job) = name.strip_suffix(".json")
            && let Ok(json) = std::fs::read_to_string(&path)
        {
            channels.insert(format!("{prefix}{job}"), json.trim().to_string());
        }
    }
}

/// Sets `CIGEN_RUST_CHANNELS` in the `environment` of each job in `root` that has channels.
pub(crate) fn apply(root: &mut Value, channels: &BTreeMap<String, String>) {
    let Some(Value::Mapping(jobs)) = root.get_mut("jobs") else {
        return;
    };
    for (job, json) in channels {
        let Some(Value::Mapping(definition)) = jobs.get_mut(job.as_str()) else {
            continue;
        };
        let environment = definition
            .entry("environment".into())
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        if let Value::Mapping(environment) = environment {
            environment.insert(VARIABLE.into(), Value::String(json.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{apply, read};
    use std::collections::BTreeMap;

    #[test]
    fn each_jobs_channels_go_in_its_environment() {
        let dir = tempfile::tempdir().unwrap();
        let channels = dir.path().join(super::DIR);
        std::fs::create_dir_all(channels.join("build")).unwrap();
        std::fs::write(channels.join("test.json"), "{\"stable\":\"aa\"}\n").unwrap();
        std::fs::write(channels.join("build/lint.json"), "{\"nightly\":\"bb\"}").unwrap();
        let read = read(dir.path());
        assert_eq!(read.len(), 2, "{read:?}");
        let mut root: serde_yaml::Value = serde_yaml::from_str(
            "jobs:\n  test:\n    environment:\n      A: b\n  build/lint: {}\n  docs: {}\n",
        )
        .unwrap();
        apply(&mut root, &read);
        assert_eq!(root["jobs"]["test"]["environment"]["A"], "b");
        assert_eq!(
            root["jobs"]["test"]["environment"]["CIGEN_RUST_CHANNELS"],
            "{\"stable\":\"aa\"}"
        );
        assert_eq!(
            root["jobs"]["build/lint"]["environment"]["CIGEN_RUST_CHANNELS"],
            "{\"nightly\":\"bb\"}"
        );
        assert!(root["jobs"]["docs"].get("environment").is_none());
    }

    #[test]
    fn a_plan_that_skips_nothing_still_hands_jobs_their_channels() {
        let main = "version: 2.1\njobs:\n  test: { docker: [{ image: cimg/base:current }], steps: [{ run: make }] }\n  hold: { type: approval }\nworkflows:\n  ci:\n    jobs: [hold, { test: { requires: [hold] } }]\n";
        let channels = [("test".to_string(), "{\"stable\":\"aa\"}".to_string())].into();
        let planned =
            super::super::plan(main, &Default::default(), &channels, &Default::default()).unwrap();
        let root: serde_yaml::Value = serde_yaml::from_str(&planned.text).unwrap();
        assert_eq!(
            root["jobs"]["test"]["environment"]["CIGEN_RUST_CHANNELS"],
            "{\"stable\":\"aa\"}"
        );
        assert!(planned.skipped.is_empty() && planned.dropped_approvals.is_empty());
        assert!(planned.text.contains("\"hold\""), "{}", planned.text);
        // With no channels, the config is left as it was.
        let unchanged = super::super::plan(
            main,
            &Default::default(),
            &BTreeMap::new(),
            &Default::default(),
        )
        .unwrap();
        assert_eq!(unchanged.text, main);
    }
}
