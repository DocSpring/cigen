use super::*;
use crate::modules::Context;
use crate::schema::Step;
use serde_yaml::Value;
use std::fs;
use tempfile::TempDir;

const PNPM_PROJECT: &[(&str, &str)] = &[
    (
        "package.json",
        "{\"packageManager\": \"pnpm@9.15.0\", \"devDependencies\": {\"@playwright/test\": \"1.49.0\"}}",
    ),
    ("pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
];

fn project(files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, contents) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    dir
}

fn playwright(params: &str, dir: &TempDir) -> Result<Box<dyn Module>> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    load(&params, &Context::project(dir.path()))
}

fn error(result: Result<Box<dyn Module>>) -> String {
    format!("{:#}", result.err().expect("an error"))
}

fn names(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .map(|step| match step {
            Step::Run(run) => run.name.clone().unwrap(),
            Step::Uses(uses) => uses.name.clone().unwrap(),
            other => panic!("unexpected step {other:?}"),
        })
        .collect()
}

fn find<'a>(steps: &'a [Step], name: &str) -> &'a Step {
    steps
        .iter()
        .find(|step| match step {
            Step::Run(run) => run.name.as_deref() == Some(name),
            Step::Uses(uses) => uses.name.as_deref() == Some(name),
            _ => false,
        })
        .unwrap_or_else(|| panic!("no step `{name}`"))
}

fn command(step: &Step) -> String {
    let Step::Run(run) = step else {
        panic!("expected a run step")
    };
    run.run.command().to_string()
}

fn condition(step: &Step) -> Option<String> {
    match step {
        Step::Run(run) => run.condition.clone(),
        Step::Uses(uses) => uses.condition.clone(),
        _ => None,
    }
}

mod circleci;
// They run the generated shell under `sh`, with stubs on `PATH` and a symlink: Unix only.
#[cfg(unix)]
mod macos;
mod runners;
mod save;

#[test]
fn by_default_it_caches_the_browsers_and_the_system_packages() {
    let dir = project(PNPM_PROJECT);
    let module = playwright("{}", &dir).unwrap();
    let steps = module.expand("github").unwrap().before;
    assert_eq!(
        names(&steps),
        [
            "Find Playwright's version",
            "Restore Playwright's browsers",
            "Restore Playwright's system packages",
            "Install Playwright's system packages",
            "Prune Playwright's system packages",
            "Save Playwright's system packages",
            "Install Playwright's browsers",
            "Save Playwright's browsers",
        ]
    );
    assert!(
        command(find(&steps, "Find Playwright's version"))
            .contains("pnpm exec playwright --version")
    );
    let Step::Uses(browsers) = find(&steps, "Restore Playwright's browsers") else {
        panic!()
    };
    assert_eq!(
        browsers.with["key"],
        Value::from(
            "playwright-browsers-v2-${{ runner.os }}-${{ runner.arch }}-${{ steps.playwright_version.outputs.os }}-${{ steps.playwright_version.outputs.version }}-chromium"
        )
    );
    assert_eq!(browsers.with["path"], Value::from("~/.cache/ms-playwright"));
    let Step::Uses(restore) = find(&steps, "Restore Playwright's system packages") else {
        panic!()
    };
    assert_eq!(
        restore.with["key"],
        Value::from(
            "playwright-debs-v2-${{ runner.arch }}-${{ steps.playwright_version.outputs.os }}-chromium_newest"
        )
    );
    assert_eq!(
        restore.with["restore-keys"],
        Value::from(
            "playwright-debs-v2-${{ runner.arch }}-${{ steps.playwright_version.outputs.os }}-chromium_"
        )
    );
    // The save key names the packages kept, so it changes when the mirror does.
    // Its prefix, the restore's, reaches the script through the step's `env` (#584).
    let prune_step = find(&steps, "Prune Playwright's system packages");
    let prune = command(prune_step);
    assert!(
        prune.contains("echo \"key=${CIGEN_DEBS_PREFIX}$names\""),
        "{prune}"
    );
    let Step::Run(prune_run) = prune_step else {
        panic!()
    };
    assert_eq!(
        prune_run.env["CIGEN_DEBS_PREFIX"],
        "playwright-debs-v2-${{ runner.arch }}-${{ steps.playwright_version.outputs.os }}-chromium_"
    );
    assert!(!prune.contains("${{"), "{prune}");
    let Step::Uses(save) = find(&steps, "Save Playwright's system packages") else {
        panic!()
    };
    assert_eq!(
        save.with["key"],
        Value::from("${{ steps.playwright_debs_prune.outputs.key }}")
    );
    let install = command(find(&steps, "Install Playwright's system packages"));
    assert!(install.contains("Dir::Cache::Archives"), "{install}");
    assert!(
        install.contains("pnpm exec playwright install-deps chromium"),
        "{install}"
    );
    assert_eq!(
        condition(find(&steps, "Prune Playwright's system packages")).as_deref(),
        Some("always() && runner.os == 'Linux'")
    );
    assert_eq!(
        condition(find(&steps, "Save Playwright's system packages")).as_deref(),
        Some(format!(
            "runner.os == 'Linux' && (github.event_name == 'schedule' || github.ref == format('refs/heads/{{0}}', github.event.repository.default_branch)) && {} && steps.playwright_debs_prune.outputs.count != '0' && steps.playwright_debs.outputs.cache-matched-key != steps.playwright_debs_prune.outputs.key",
            crate::github_events::recording_event()
        ))
        .as_deref()
    );
    // The system packages are already installed, so no `--with-deps`.
    assert_eq!(
        command(find(&steps, "Install Playwright's browsers")),
        "pnpm exec playwright install chromium"
    );
}

#[test]
fn without_the_deb_cache_it_installs_with_deps_and_without_system_deps_it_installs_none() {
    let dir = project(PNPM_PROJECT);
    let module = playwright("{deb_cache: false, browsers: [chromium, firefox]}", &dir).unwrap();
    let steps = module.expand("github").unwrap().before;
    assert_eq!(steps.len(), 4);
    assert_eq!(
        command(find(&steps, "Install Playwright's browsers")),
        "pnpm exec playwright install --with-deps chromium firefox"
    );

    let module = playwright("{system_deps: false}", &dir).unwrap();
    let steps = module.expand("github").unwrap().before;
    assert_eq!(steps.len(), 4);
    assert_eq!(
        command(find(&steps, "Install Playwright's browsers")),
        "pnpm exec playwright install chromium"
    );
}

#[test]
fn the_package_manager_decides_how_playwright_runs_and_path_where() {
    let dir = project(&[
        (
            "e2e/package.json",
            "{\"devDependencies\": {\"playwright\": \"1.49.0\"}}",
        ),
        ("e2e/package-lock.json", "{}"),
    ]);
    let module = playwright("{path: e2e, save_branch: release/stable}", &dir).unwrap();
    let steps = module.expand("github").unwrap().before;
    assert_eq!(
        command(find(&steps, "Install Playwright's browsers")),
        "cd e2e && npx --no -- playwright install chromium"
    );
    assert!(
        condition(find(&steps, "Save Playwright's system packages"))
            .unwrap()
            .contains("github.ref == 'refs/heads/release/stable'")
    );
    assert_eq!(
        module.inputs(),
        [
            "e2e/package-lock.json",
            "e2e/package.json",
            "e2e/playwright.config.*"
        ]
    );
}

#[test]
fn mistakes_fail_with_a_fix() {
    let dir = project(PNPM_PROJECT);
    for (params, expected) in [
        ("{browsers: [safari]}", "unknown browser `safari`"),
        ("{browsers: []}", "`browsers` is empty"),
        (
            "{system_deps: false, deb_cache: true}",
            "`deb_cache: true` needs `system_deps: true`",
        ),
        (
            "{save_branch: 'main; rm -rf /'}",
            "`save_branch: main; rm -rf /` can only contain",
        ),
        ("{path: missing}", "isn't a directory"),
    ] {
        let message = error(playwright(params, &dir));
        assert!(message.contains(expected), "{params}: {message}");
    }
    let message = error(
        playwright("{}", &dir)
            .unwrap()
            .expand("gitlab")
            .map(|_| -> Box<dyn Module> { unreachable!() }),
    );
    assert!(
        message.contains("supports GitHub Actions and CircleCI, not `gitlab`"),
        "{message}"
    );

    let without = project(&[("package.json", "{}"), ("package-lock.json", "{}")]);
    let message = error(playwright("{}", &without));
    assert!(
        message.contains("doesn't depend on `@playwright/test`"),
        "{message}"
    );
}

#[test]
fn each_browser_set_has_its_own_deb_caches() {
    // Other browsers need other packages. The set is sorted and ends in `_`, so `chromium_`
    // never restores a `chromium-headless-shell_` or `chromium+firefox_` cache.
    let dir = project(PNPM_PROJECT);
    for (browsers, set) in [
        ("[chromium]", "chromium_"),
        ("[webkit, chromium, webkit]", "chromium+webkit_"),
        ("[chromium-headless-shell]", "chromium-headless-shell_"),
    ] {
        let steps = playwright(&format!("{{browsers: {browsers}}}"), &dir)
            .unwrap()
            .expand("github")
            .unwrap()
            .before;
        let Step::Uses(restore) = find(&steps, "Restore Playwright's system packages") else {
            panic!()
        };
        assert_eq!(
            restore.with["restore-keys"],
            Value::from(format!(
                "playwright-debs-v2-${{{{ runner.arch }}}}-${{{{ steps.playwright_version.outputs.os }}}}-{set}"
            )),
            "{browsers}"
        );
    }
}
