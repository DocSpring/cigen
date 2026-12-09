//! The download cache on GitHub: setup-node's own is off, the module restores on every ref and
//! saves only on `save_branch` under a trusted trigger.
use super::*;
use crate::github_events::recording_event;
use crate::modules::steps::{CACHE_RESTORE, CACHE_SAVE};

const PREFIX: &str = "node-v1-${{ runner.os }}-${{ runner.arch }}-pnpm-";

/// The step that asks the package manager where its cache is, `cd` being `cd <path> && `.
fn find(cd: &str, command: &str, name: &str) -> String {
    format!(
        "Find the {name} cache: dir=$({cd}{command})\nif [ -z \"$dir\" ]; then\n  echo \"{name} didn't say where its cache is\" >&2\n  exit 1\nfi\necho \"dir=$dir\" >> \"$GITHUB_OUTPUT\""
    )
}

#[test]
fn github_restores_everywhere_and_saves_only_on_the_default_branch() {
    let dir = project(PNPM);
    let expansion = node("{}", &dir).unwrap().expand("github").unwrap();
    let before = summary(&expansion.before);
    assert_eq!(before.len(), 6, "{before:#?}");
    assert_eq!(before[2], find("", "pnpm store path --silent", "pnpm"));
    let key = format!("{PREFIX}${{{{ hashFiles('pnpm-lock.yaml') }}}}");
    let path = "${{ steps.node_cache_dir.outputs.dir }}";
    assert_eq!(
        before[3],
        format!(
            "Restore the pnpm cache: {CACHE_RESTORE} {{\"key\":\"{key}\",\"path\":\"{path}\",\"restore-keys\":\"{PREFIX}\"}}"
        )
    );
    assert_eq!(
        before[4],
        "Install dependencies: pnpm install --frozen-lockfile"
    );
    assert_eq!(
        before[5],
        format!(
            "Save the pnpm cache: {CACHE_SAVE} {{\"key\":\"{key}\",\"path\":\"{path}\"}} if (github.event_name == 'schedule' || github.ref == format('refs/heads/{{0}}', github.event.repository.default_branch)) && {} && steps.node_cache.outputs.cache-hit != 'true'",
            recording_event()
        )
    );
    assert!(expansion.after.is_empty());
}

#[test]
fn save_branch_names_the_branch_and_star_lets_every_branch_save() {
    let dir = project(PNPM);
    let save = |params: &str| {
        let expansion = node(params, &dir).unwrap().expand("github").unwrap();
        summary(&expansion.before)[5].clone()
    };
    let tail = format!(
        "{} && steps.node_cache.outputs.cache-hit != 'true'",
        recording_event()
    );
    let release = save("{ save_branch: release/1 }");
    assert!(
        release.ends_with(&format!(
            "}} if github.ref == 'refs/heads/release/1' && {tail}"
        )),
        "{release}"
    );
    // Set to `main`, it's compared literally, not with the default branch.
    let main = save("{ save_branch: main }");
    assert!(
        main.ends_with(&format!("}} if github.ref == 'refs/heads/main' && {tail}")),
        "{main}"
    );
    let every = save("{ save_branch: '*' }");
    assert!(every.ends_with(&format!("}} if {tail}")), "{every}");
    assert!(
        error(node("{ save_branch: refs/heads/main }", &dir)).contains("must be a branch name")
    );
}

/// Without the install, the job's own steps fill the cache, so it's saved after them.
#[test]
fn without_the_install_the_cache_is_saved_after_the_jobs_steps() {
    let dir = project(PNPM);
    let expansion = node("{ install: false }", &dir)
        .unwrap()
        .expand("github")
        .unwrap();
    let before = summary(&expansion.before);
    assert_eq!(before.len(), 4, "{before:#?}");
    assert!(
        before[3].starts_with("Restore the pnpm cache:"),
        "{before:#?}"
    );
    let after = summary(&expansion.after);
    assert_eq!(after.len(), 1, "{after:#?}");
    assert!(after[0].starts_with("Save the pnpm cache:"), "{after:#?}");
}

/// Each package manager is asked where its cache is, as setup-node asks, in `path`.
#[test]
fn each_package_manager_names_its_cache() {
    for (manager, lockfile, command, name) in [
        (
            "npm@10.9.0",
            "package-lock.json",
            "npm config get cache",
            "npm",
        ),
        ("yarn@1.22.22", "yarn.lock", "yarn cache dir", "yarn"),
        (
            "yarn@4.5.0",
            "yarn.lock",
            "yarn config get cacheFolder",
            "yarn",
        ),
    ] {
        let dir = project(&[
            (
                "web/package.json",
                &format!(r#"{{"packageManager": "{manager}"}}"#),
            ),
            (&format!("web/{lockfile}"), ""),
        ]);
        let before = summary(
            &node("{ path: web, version: preinstalled }", &dir)
                .unwrap()
                .expand("github")
                .unwrap()
                .before,
        );
        let found = before
            .iter()
            .find(|step| step.starts_with("Find the"))
            .unwrap();
        assert_eq!(*found, find("cd web && ", command, name));
        let restore = before
            .iter()
            .find(|step| step.starts_with("Restore the"))
            .unwrap();
        assert!(
            restore.contains(&format!("hashFiles('web/{lockfile}')")),
            "{restore}"
        );
        assert!(
            restore.contains("\"path\":\"${{ steps.node_cache_dir_web.outputs.dir }}\""),
            "{restore}"
        );
    }
}

#[test]
fn without_the_cache_there_are_no_cache_steps() {
    let dir = project(PNPM);
    let before = summary(
        &node("{ cache: false }", &dir)
            .unwrap()
            .expand("github")
            .unwrap()
            .before,
    );
    assert!(
        !before.iter().any(|step| step.contains("cache:")),
        "{before:#?}"
    );
    assert!(
        before[1].contains("\"package-manager-cache\":false"),
        "{before:#?}"
    );
}
