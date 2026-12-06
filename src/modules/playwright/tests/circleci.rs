//! The steps the module adds on CircleCI.

use super::*;

fn circleci(params: &str) -> Vec<Step> {
    let dir = project(PNPM_PROJECT);
    playwright(params, &dir)
        .unwrap()
        .expand("circleci")
        .unwrap()
        .before
}

fn keys(step: &Step) -> Vec<String> {
    match step {
        Step::RestoreCache { restore_cache } => restore_cache.keys.clone(),
        Step::SaveCache { save_cache } => vec![save_cache.key.clone().unwrap()],
        other => panic!("expected a cache step, got {other:?}"),
    }
}

fn circleci_names(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .map(|step| match step {
            Step::Run(run) => run.name.clone().unwrap(),
            Step::RestoreCache { restore_cache } => restore_cache.name.clone().unwrap(),
            Step::SaveCache { save_cache } => save_cache.name.clone().unwrap(),
            other => panic!("unexpected step {other:?}"),
        })
        .collect()
}

#[test]
fn circleci_caches_the_browsers_and_packages_per_branch_falling_back_to_save_branch() {
    let steps = circleci("{browsers: [webkit, chromium], save_branch: trunk}");
    assert_eq!(
        circleci_names(&steps),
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
    let browsers = "playwright-browsers-v2-{{ arch }}-{{ checksum \"node_modules/.cache/cigen-playwright/playwright_version-browsers\" }}-";
    assert_eq!(
        keys(&steps[1]),
        [
            format!("{browsers}{{{{ .Branch }}}}~"),
            format!("{browsers}trunk~")
        ]
    );
    assert_eq!(keys(&steps[7]), [format!("{browsers}{{{{ .Branch }}}}~")]);
    let debs = "playwright-debs-v2-{{ arch }}-{{ checksum \"node_modules/.cache/cigen-playwright/playwright_version-os\" }}-";
    assert_eq!(
        keys(&steps[2]),
        [format!("{debs}{{{{ .Branch }}}}~"), format!("{debs}trunk~")]
    );
    assert_eq!(
        keys(&steps[5]),
        [format!(
            "{debs}{{{{ .Branch }}}}~{{{{ checksum \"node_modules/.cache/cigen-playwright/playwright_version-debs\" }}}}"
        )]
    );
    // The browsers key follows Playwright's version and the browsers in order; the packages
    // only the OS release and the set of browsers.
    let version = command(&steps[0]);
    assert!(
        version.contains(
            "printf '%s\\n' \"$version\" \"$os\" webkit-chromium > \"node_modules/.cache/cigen-playwright/playwright_version-browsers\""
        ),
        "{version}"
    );
    assert!(
        version.contains(
            "printf '%s\\n' \"$os\" chromium+webkit > \"node_modules/.cache/cigen-playwright/playwright_version-os\""
        ),
        "{version}"
    );
    assert!(!version.contains("GITHUB_OUTPUT"), "{version}");
    // The prune step runs after a failure too, so apt's configuration never stays behind.
    let Step::Run(prune) = &steps[4] else {
        panic!("expected a run step")
    };
    assert_eq!(prune.extra.get("when"), Some(&Value::from("always")));
    let prune = command(&steps[4]);
    assert!(!prune.contains("GITHUB_OUTPUT"), "{prune}");
    // A `macos:` job has no apt: both apt steps stop first, and the save finds nothing.
    for step in [&steps[3], &steps[4]] {
        let script = command(step);
        assert!(
            script.contains("if [ \"$(uname -s)\" != Linux ]; then"),
            "{script}"
        );
    }
    assert_eq!(
        command(&steps[6]),
        "pnpm exec playwright install webkit chromium"
    );
}

#[test]
fn circleci_without_the_deb_cache_installs_with_deps() {
    let steps = circleci("{deb_cache: false}");
    assert_eq!(
        circleci_names(&steps),
        [
            "Find Playwright's version",
            "Restore Playwright's browsers",
            "Install Playwright's browsers",
            "Save Playwright's browsers",
        ]
    );
    assert_eq!(
        command(&steps[2]),
        "pnpm exec playwright install --with-deps chromium"
    );
}

#[test]
fn two_modules_in_one_circleci_job_keep_their_own_key_files() {
    let dir = project(&[
        ("package.json", "{\"packageManager\": \"pnpm@9.15.0\"}"),
        ("pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
        (
            "e2e/app/package.json",
            "{\"devDependencies\": {\"@playwright/test\": \"1.49.0\"}}",
        ),
    ]);
    let steps = playwright("{path: e2e/app}", &dir)
        .unwrap()
        .expand("circleci")
        .unwrap()
        .before;
    let version = command(&steps[0]);
    assert!(
        version.contains(
            "e2e/app/node_modules/.cache/cigen-playwright/playwright_version_e2e_sapp-browsers\""
        ),
        "{version}"
    );
}
