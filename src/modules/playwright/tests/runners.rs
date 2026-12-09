//! The runners and projects the module meets: distributions, root containers, two modules
//! in a job, npm without Playwright installed, and workspace members.
use super::*;

#[test]
fn the_browser_cache_is_keyed_by_the_os_release() {
    // Playwright downloads a build per distribution into the same directory name, so a cache
    // from Ubuntu 22.04 must never restore on 24.04.
    let dir = project(PNPM_PROJECT);
    let steps = playwright("{}", &dir)
        .unwrap()
        .expand("github")
        .unwrap()
        .before;
    let Step::Uses(browsers) = find(&steps, "Restore Playwright's browsers") else {
        panic!()
    };
    assert_eq!(
        browsers.with["key"],
        Value::from(
            "playwright-browsers-v2-${{ runner.os }}-${{ runner.arch }}-${{ steps.playwright_version.outputs.os }}-${{ steps.playwright_version.outputs.version }}-chromium"
        )
    );
}

#[test]
fn root_runs_apt_without_sudo() {
    // Container jobs run as root, often without sudo installed.
    let dir = project(PNPM_PROJECT);
    let steps = playwright("{}", &dir)
        .unwrap()
        .expand("github")
        .unwrap()
        .before;
    for name in [
        "Install Playwright's system packages",
        "Prune Playwright's system packages",
    ] {
        let script = command(find(&steps, name));
        assert!(
            script.starts_with("SUDO=$([ \"$(id -u)\" = 0 ] || echo sudo)\n"),
            "{name}: {script}"
        );
        assert!(!script.contains("\nsudo "), "{name}: {script}");
        assert!(!script.contains("| sudo "), "{name}: {script}");
    }
}

#[test]
fn two_playwright_modules_in_one_job_have_distinct_step_ids() {
    let dir = project(&[
        (
            "e2e/package.json",
            "{\"devDependencies\": {\"playwright\": \"1.49.0\"}}",
        ),
        ("e2e/package-lock.json", "{}"),
        (
            "admin/e2e/package.json",
            "{\"devDependencies\": {\"playwright\": \"1.49.0\"}}",
        ),
        ("admin/e2e/package-lock.json", "{}"),
    ]);
    let mut ids = Vec::new();
    for path in ["e2e", "admin/e2e"] {
        let steps = playwright(&format!("{{path: {path}}}"), &dir)
            .unwrap()
            .expand("github")
            .unwrap()
            .before;
        for step in &steps {
            let extra = match step {
                Step::Run(run) => &run.extra,
                Step::Uses(uses) => &uses.extra,
                _ => continue,
            };
            if let Some(id) = extra.get("id") {
                ids.push(id.as_str().unwrap().to_string());
            }
        }
        // Conditions and keys name the same ids.
        let save = condition(find(&steps, "Save Playwright's system packages")).unwrap();
        assert!(
            !save.contains("steps.playwright_debs.") || path == ".",
            "{save}"
        );
    }
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "{ids:?}");
}

#[test]
fn npx_never_downloads_playwright() {
    let dir = project(&[
        (
            "package.json",
            "{\"devDependencies\": {\"playwright\": \"1.49.0\"}}",
        ),
        ("package-lock.json", "{}"),
    ]);
    let steps = playwright("{}", &dir)
        .unwrap()
        .expand("github")
        .unwrap()
        .before;
    assert!(
        command(find(&steps, "Find Playwright's version"))
            .contains("npx --no -- playwright --version")
    );
    assert_eq!(
        command(find(&steps, "Install Playwright's browsers")),
        "npx --no -- playwright install chromium"
    );
}

#[test]
fn a_workspace_member_takes_the_package_manager_from_the_workspace_root() {
    let dir = project(&[
        ("package.json", "{\"packageManager\": \"pnpm@9.15.0\"}"),
        ("pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
        (
            "packages/e2e/package.json",
            "{\"devDependencies\": {\"@playwright/test\": \"1.49.0\"}}",
        ),
    ]);
    let module = playwright("{path: packages/e2e}", &dir).unwrap();
    let steps = module.expand("github").unwrap().before;
    assert_eq!(
        command(find(&steps, "Install Playwright's browsers")),
        "cd packages/e2e && pnpm exec playwright install chromium"
    );
    // Backticks inside the double-quoted message would run the path as a command.
    let version = command(find(&steps, "Find Playwright's version"));
    assert!(
        version.contains("echo \"Playwright isn't installed in 'packages/e2e';"),
        "{version}"
    );
    assert!(!version.contains('`'), "{version}");
    let inputs = module.inputs();
    assert!(inputs.contains(&"pnpm-lock.yaml".to_string()), "{inputs:?}");
    assert!(
        inputs.contains(&"packages/e2e/package.json".to_string()),
        "{inputs:?}"
    );
}
