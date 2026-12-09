//! On GitHub, the download cache is restored on every ref and saved only on `save_branch` under
//! a trusted trigger: unset, the repository's default branch, read from the event; set, that
//! branch literally; `"*"`, every branch.
use super::*;
use crate::github_events::recording_event;
use crate::schema::Step;
use std::fs;

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, contents) in files {
        fs::write(dir.path().join(path), contents).unwrap();
    }
    dir
}

fn steps(params: &str, dir: &tempfile::TempDir) -> Vec<Step> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    load(&params, &Context::project(dir.path()))
        .unwrap()
        .expand("github")
        .unwrap()
        .before
}

fn condition(steps: &[Step], name: &str) -> String {
    steps
        .iter()
        .find_map(|step| match step {
            Step::Run(run) if run.name.as_deref() == Some(name) => run.condition.clone(),
            Step::Uses(uses) if uses.name.as_deref() == Some(name) => uses.condition.clone(),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no step `{name}` with a condition"))
}

#[test]
fn only_save_branch_saves_the_downloads() {
    let dir = project(&[
        (".python-version", "3.13\n"),
        ("requirements.txt", "pytest==8.3.4\n"),
    ]);
    let save = |params: &str| condition(&steps(params, &dir), "Save Python downloads");
    let tail = format!(
        "{} && steps.python_cache.outputs.cache-hit != 'true'",
        recording_event()
    );
    assert_eq!(
        save("{}"),
        format!(
            "(github.event_name == 'schedule' || github.ref == format('refs/heads/{{0}}', github.event.repository.default_branch)) && {tail}"
        )
    );
    // Set to `main`, it's compared literally, not with the default branch.
    assert_eq!(
        save("{save_branch: main}"),
        format!("github.ref == 'refs/heads/main' && {tail}")
    );
    assert_eq!(
        save("{save_branch: release/stable}"),
        format!("github.ref == 'refs/heads/release/stable' && {tail}")
    );
    assert_eq!(save("{save_branch: '*'}"), tail);
}

/// uv prunes its cache only in a run that saves it.
#[test]
fn uv_prunes_only_when_it_saves() {
    let dir = project(&[(".python-version", "3.13\n"), ("uv.lock", "version = 1\n")]);
    for params in ["{}", "{save_branch: trunk}", "{save_branch: '*'}"] {
        let steps = steps(params, &dir);
        assert_eq!(
            condition(&steps, "Prune the uv cache"),
            condition(&steps, "Save Python downloads"),
            "{params}"
        );
    }
}
