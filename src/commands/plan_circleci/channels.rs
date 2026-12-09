//! The manifests the setup job's plan resolved each job's Rust channels to, and what its
//! command inputs printed (#242), handed to the job through its `environment` in the config it
//! continues with (`CIGEN_RUST_CHANNELS`, `CIGEN_COMMAND_OUTPUTS`), so the job hashes them
//! without fetching the channels or running the commands. `cigen plan --hash-dir` writes them
//! beside the hashes, as `.rust-channels/<job>.json` and `.command-outputs/<job>.json` (a
//! generated job name never starts with `.`).
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// The directory under the hash directory that holds the Rust channels.
pub(crate) const DIR: &str = ".rust-channels";
/// The directory under the hash directory that holds the command outputs.
pub(crate) const COMMANDS_DIR: &str = ".command-outputs";

/// The variable the job's `cigen hash` reads the Rust channels from.
const VARIABLE: &str = "CIGEN_RUST_CHANNELS";
/// The variable the job's `cigen hash` reads the command outputs from.
const COMMANDS_VARIABLE: &str = "CIGEN_COMMAND_OUTPUTS";

/// What the plan hands each job: by job name, each variable's JSON.
pub(crate) type Handed = BTreeMap<String, BTreeMap<&'static str, String>>;

/// Each job's channels and command outputs as JSON, by job name, from `hash_dir`. Anything
/// unreadable is left out: that job resolves its channels, or runs its commands, itself.
pub(crate) fn read(hash_dir: &Path) -> Handed {
    let mut handed = Handed::new();
    for (dir, variable) in [(DIR, VARIABLE), (COMMANDS_DIR, COMMANDS_VARIABLE)] {
        let mut found = BTreeMap::new();
        collect(&hash_dir.join(dir), "", &mut found);
        for (job, json) in found {
            handed.entry(job).or_default().insert(variable, json);
        }
    }
    handed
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

/// Sets each job's variables in the `environment` of each job in `root` that has any.
pub(crate) fn apply(root: &mut Value, handed: &Handed) {
    let Some(Value::Mapping(jobs)) = root.get_mut("jobs") else {
        return;
    };
    for (job, variables) in handed {
        let Some(Value::Mapping(definition)) = jobs.get_mut(job.as_str()) else {
            continue;
        };
        let environment = definition
            .entry("environment".into())
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        if let Value::Mapping(environment) = environment {
            for (variable, json) in variables {
                environment.insert((*variable).into(), Value::String(escaped(json)));
            }
        }
    }
}

/// `text` with each `<<` escaped as `\<<`, as CircleCI documents: the continuation config is
/// compiled like any other, so a command's output holding `<< pipeline.id >>` would otherwise be
/// filled in, or refused as a value CircleCI doesn't know. CircleCI drops the backslash, so the
/// job gets the text as the plan handed it. A `\<<` already there gets its own escape, and so
/// stays `\<<`.
fn escaped(text: &str) -> String {
    text.replace("<<", "\\<<")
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
        let commands = dir.path().join(super::COMMANDS_DIR);
        std::fs::create_dir_all(&commands).unwrap();
        std::fs::write(commands.join("test.json"), "{\"date\":{\"sha256\":\"cc\"}}").unwrap();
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
        assert_eq!(
            root["jobs"]["test"]["environment"]["CIGEN_COMMAND_OUTPUTS"],
            "{\"date\":{\"sha256\":\"cc\"}}"
        );
        assert!(root["jobs"]["build/lint"]["environment"]["CIGEN_COMMAND_OUTPUTS"].is_null());
        assert!(root["jobs"]["docs"].get("environment").is_none());
    }

    #[test]
    fn a_pipeline_value_in_an_output_is_escaped() {
        assert_eq!(
            super::escaped(r#"{"v":"<< pipeline.id >> \\<< x"}"#),
            r#"{"v":"\<< pipeline.id >> \\\<< x"}"#
        );
    }

    #[test]
    fn a_plan_that_skips_nothing_still_hands_jobs_their_channels() {
        let main = "version: 2.1\njobs:\n  test: { docker: [{ image: cimg/base:current }], steps: [{ run: make }] }\n  hold: { type: approval }\nworkflows:\n  ci:\n    jobs: [hold, { test: { requires: [hold] } }]\n";
        let channels = [(
            "test".to_string(),
            [("CIGEN_RUST_CHANNELS", "{\"stable\":\"aa\"}".to_string())].into(),
        )]
        .into();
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
