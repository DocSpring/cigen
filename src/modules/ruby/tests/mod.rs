//! The ruby module's unit tests, by provider, and for versions and inputs.
use super::*;
use crate::modules::Context;
use crate::schema::Step;
use std::fs;
use tempfile::TempDir;

pub(super) fn project(files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, contents) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    dir
}

pub(super) const APP: &[(&str, &str)] = &[
    ("Gemfile", "source 'https://rubygems.org'\n"),
    ("Gemfile.lock", "GEM\n"),
    (".ruby-version", "3.4.1\n"),
];

pub(super) fn ruby(params: &str, dir: &TempDir) -> Result<Box<dyn Module>> {
    ruby_on(params, dir, "")
}

pub(super) fn ruby_on(params: &str, dir: &TempDir, image: &str) -> Result<Box<dyn Module>> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    load(
        &params,
        &Context {
            root: dir.path(),
            image,
            job: "test",
            hashed: false,
            env: Vec::new(),
            default_branch: "main",
        },
    )
}

pub(super) fn error(result: Result<Box<dyn Module>>) -> String {
    format!("{:#}", result.err().expect("an error"))
}

/// Each step as `name: what it runs or uses`.
pub(super) fn summary(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .map(|step| match step {
            Step::Run(run) => format!(
                "{}: {}",
                run.name.as_deref().unwrap(),
                run.run.command().trim()
            ),
            Step::Uses(uses) => {
                let with = serde_json::to_string(&uses.with).unwrap();
                let condition = uses
                    .condition
                    .as_deref()
                    .map(|condition| format!(" if {condition}"))
                    .unwrap_or_default();
                format!(
                    "{}: {} {with}{condition}",
                    uses.name.as_deref().unwrap(),
                    uses.uses
                )
            }
            Step::RestoreCache { restore_cache } => {
                format!("restore: {}", restore_cache.keys.join(" | "))
            }
            Step::SaveCache { save_cache } => format!(
                "save: {} {}",
                save_cache.key.as_deref().unwrap(),
                save_cache.paths.join(",")
            ),
            Step::Custom(_) | Step::Modules { .. } => "custom".to_string(),
        })
        .collect()
}

mod circleci;
mod github;
mod given;
mod groups;
mod version;
