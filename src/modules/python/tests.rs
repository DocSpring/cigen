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

fn install(params: &str, dir: &tempfile::TempDir) -> String {
    steps(params, dir)
        .iter()
        .find_map(|step| match step {
            Step::Run(run) if run.name.as_deref() == Some("Install Python dependencies") => {
                Some(run.run.command().to_string())
            }
            _ => None,
        })
        .expect("an install step")
}

fn refused(params: &str, dir: &tempfile::TempDir) -> String {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    match load(&params, &Context::project(dir.path())) {
        Ok(_) => panic!("{params:?} loaded"),
        Err(error) => error.to_string(),
    }
}

/// uv's workspace, all-extras and only-group flags (#784), as pydantic's CI uses them.
#[test]
fn uv_takes_all_packages_all_extras_and_only_groups() {
    let dir = project(&[(".python-version", "3.13\n"), ("uv.lock", "version = 1\n")]);
    assert_eq!(
        install(
            "{all_packages: true, all_extras: true, groups: [testing]}",
            &dir
        ),
        "uv sync --locked --all-packages --all-extras --group testing\n"
    );
    assert_eq!(
        install("{only_groups: [build, lint]}", &dir),
        "uv sync --locked --only-group build --only-group lint\n"
    );
    // uv refuses each pair, so cigen says which parameter to drop.
    assert!(refused("{only_groups: [build], groups: [test]}", &dir).contains("`only_groups`"));
    assert!(refused("{all_extras: true, extras: [docs]}", &dir).contains("`all_extras`"));
    assert!(refused("{only_groups: ['a b']}", &dir).contains("only_groups"));
}

#[test]
fn the_uv_flags_are_refused_with_pip() {
    let dir = project(&[
        (".python-version", "3.13\n"),
        ("requirements.txt", "pytest==8.3.4\n"),
    ]);
    for params in [
        "{all_packages: true}",
        "{all_extras: true}",
        "{only_groups: [build]}",
    ] {
        assert!(refused(params, &dir).contains("for uv"), "{params}");
    }
}

fn names(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .map(|step| match step {
            Step::Run(run) => run.name.clone().unwrap_or_default(),
            Step::Uses(uses) => uses.name.clone().unwrap_or_default(),
            _ => String::new(),
        })
        .collect()
}

/// `install: false` alone installs Python and nothing else, in a project with no lockfile and no
/// `requirements.txt`, as polars' jobs do before their own `uv pip install` (#869).
#[test]
fn install_false_needs_no_lockfile_and_caches_nothing() {
    let dir = project(&[
        (".python-version", "3.13\n"),
        ("pyproject.toml", "[project]\nname = \"demo\"\n"),
    ]);
    let params: Mapping = serde_yaml::from_str("{install: false}").unwrap();
    let python = load_python(&params, &Context::project(dir.path())).unwrap();
    let resolved = python.resolved();
    assert_eq!(resolved["cache"], false);
    assert_eq!(resolved["package_manager"], "pip");
    assert_eq!(resolved["version"], "3.13");
    assert!(
        python
            .inputs()
            .iter()
            .any(|input| input.trim_start_matches('/') == ".python-version"),
        "{:?}",
        python.inputs()
    );
    assert_eq!(
        names(&steps("{install: false}", &dir)),
        ["Set up Python"],
        "only setup-python: no uv, no cache restore"
    );

    // A cache needs an install to fill it.
    assert!(refused("{install: false, cache: true}", &dir).contains("`cache: true`"));
    // An install still needs a file that says what to install.
    assert!(refused("{}", &dir).contains("there's no `uv.lock` or `requirements.txt`"));
}

/// With a `uv.lock`, `install: false` still sets up uv, and caches nothing unless asked.
#[test]
fn install_false_with_uv_caches_nothing_by_default() {
    let dir = project(&[(".python-version", "3.13\n"), ("uv.lock", "version = 1\n")]);
    let names = names(&steps("{install: false}", &dir));
    assert_eq!(names, ["Set up Python", "Set up uv"]);
}
