use super::expand::{PNPM_SETUP, SETUP_NODE};
use super::*;
use crate::modules::Context;
use crate::schema::Step;
use std::fs;
use tempfile::TempDir;

fn project(files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, contents) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    dir
}

fn node(params: &str, dir: &TempDir) -> Result<Box<dyn Module>> {
    node_on(params, dir, "")
}

fn node_on(params: &str, dir: &TempDir, image: &str) -> Result<Box<dyn Module>> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    load(
        &params,
        &Context {
            root: dir.path(),
            image,
        },
    )
}

fn error(result: Result<Box<dyn Module>>) -> String {
    format!("{:#}", result.err().expect("an error"))
}

/// Each step as `name: what it runs or uses`.
fn summary(steps: &[Step]) -> Vec<String> {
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
                format!("{}: {} {with}", uses.name.as_deref().unwrap(), uses.uses)
            }
            Step::RestoreCache { restore_cache } => {
                format!("restore: {}", restore_cache.keys.join(" | "))
            }
            Step::SaveCache { save_cache } => format!(
                "save: {} {}",
                save_cache.key.as_deref().unwrap(),
                save_cache.paths.join(",")
            ),
            Step::Custom(_) => "custom".to_string(),
        })
        .collect()
}

const PNPM: &[(&str, &str)] = &[
    (
        "package.json",
        r#"{"packageManager": "pnpm@9.15.0+sha512.abc"}"#,
    ),
    ("pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
    (".nvmrc", "22\n"),
];

#[test]
fn pnpm_on_github() {
    let dir = project(PNPM);
    let expansion = node("{}", &dir).unwrap().expand("github").unwrap();
    assert_eq!(
        summary(&expansion.before),
        [
            format!("Install pnpm: {PNPM_SETUP} {{}}"),
            format!(
                "Set up Node: {SETUP_NODE} {{\"cache\":\"pnpm\",\"cache-dependency-path\":\"pnpm-lock.yaml\",\"node-version-file\":\".nvmrc\"}}"
            ),
            "Install dependencies: pnpm install --frozen-lockfile".to_string(),
        ]
    );
    assert!(expansion.after.is_empty());
}

#[test]
fn pnpm_on_circleci_uses_corepack_and_a_fixed_store() {
    let dir = project(PNPM);
    let expansion = node_on("{}", &dir, "cimg/node:22.11.0")
        .unwrap()
        .expand("circleci")
        .unwrap();
    let before = summary(&expansion.before);
    assert!(before[0].starts_with("Enable Corepack:"), "{before:?}");
    assert!(
        before[0].contains("corepack enable --install-directory"),
        "{before:?}"
    );
    assert!(before[0].contains("npm_config_store_dir"), "{before:?}");
    // pnpm 11 reads only its own prefix.
    assert!(before[0].contains("pnpm_config_store_dir"), "{before:?}");
    // The image's own Corepack may be too old to verify current pnpm and Yarn releases.
    assert!(
        before[0].contains("npm install --global --prefix \"$HOME/.corepack\" corepack@0.36.0"),
        "{before:?}"
    );
    assert!(!before[0].contains("command -v corepack"), "{before:?}");
    assert_eq!(
        before[1..],
        [
            "restore: node-v1-{{ arch }}-pnpm-{{ checksum \"pnpm-lock.yaml\" }} | node-v1-{{ arch }}-pnpm-",
            "Install dependencies: pnpm install --frozen-lockfile",
        ]
    );
    assert_eq!(
        summary(&expansion.after),
        ["save: node-v1-{{ arch }}-pnpm-{{ checksum \"pnpm-lock.yaml\" }} ~/.pnpm-store"]
    );
}

#[test]
fn npm_needs_no_corepack_and_yarn_installs_by_major_version() {
    let dir = project(&[
        ("web/package.json", "{}"),
        ("web/package-lock.json", "{}"),
        ("web/.node-version", "v20.18.0\n"),
    ]);
    let module = node("{ path: web, cache: false }", &dir).unwrap();
    assert_eq!(
        summary(&module.expand("github").unwrap().before),
        [
            format!(
                "Set up Node: {SETUP_NODE} {{\"node-version-file\":\"web/.node-version\",\"package-manager-cache\":false}}"
            ),
            "Install dependencies: cd web && npm ci".to_string(),
        ]
    );
    for (version, install) in [("1.22.22", "--frozen-lockfile"), ("4.5.0", "--immutable")] {
        let dir = project(&[
            (
                "package.json",
                &format!(r#"{{"packageManager": "yarn@{version}"}}"#),
            ),
            ("yarn.lock", ""),
        ]);
        let module = node("{ version: preinstalled }", &dir).unwrap();
        let before = summary(&module.expand("github").unwrap().before);
        assert!(before[0].starts_with("Enable Corepack:"), "{before:?}");
        assert_eq!(
            before[2],
            format!("Install dependencies: yarn install {install}")
        );
    }
}

#[test]
fn circleci_checks_the_image_has_the_pinned_node() {
    let dir = project(PNPM);
    for image in [
        "cimg/node:22.11.0",
        "node:22-bookworm",
        "cimg/node:22.11.0-browsers",
    ] {
        assert!(
            node_on("{}", &dir, image)
                .unwrap()
                .expand("circleci")
                .is_ok(),
            "{image}"
        );
    }
    let wrong = node_on("{}", &dir, "cimg/node:20.18.0").unwrap();
    let message = format!("{:#}", wrong.expand("circleci").unwrap_err());
    assert!(message.contains("doesn't have Node `22`"), "{message}");
    // GitHub doesn't care about the image.
    assert!(wrong.expand("github").is_ok());
    let other = node_on("{}", &dir, "ruby:3.4").unwrap();
    let message = format!("{:#}", other.expand("circleci").unwrap_err());
    assert!(message.contains("version: preinstalled"), "{message}");
    // `preinstalled` uses whatever Node the image has, whatever `.nvmrc` says.
    let preinstalled = node_on("{ version: preinstalled }", &dir, "ruby:3.4").unwrap();
    assert!(preinstalled.expand("circleci").is_ok());
}

#[test]
fn mistakes_fail_with_a_fix() {
    let dir = project(&[("package.json", "{}")]);
    assert!(error(node("{}", &dir)).contains("add `.nvmrc`"));
    let dir = project(&[
        ("package.json", "{}"),
        (".nvmrc", "22"),
        ("pnpm-lock.yaml", ""),
        ("yarn.lock", ""),
    ]);
    assert!(error(node("{}", &dir)).contains("`pnpm-lock.yaml` and `yarn.lock` are both in `.`"));
    let dir = project(&[
        ("package.json", "{}"),
        (".nvmrc", "22"),
        ("pnpm-lock.yaml", ""),
    ]);
    assert!(error(node("{}", &dir)).contains("pnpm needs a version in `packageManager`"));
    let dir = project(&[
        ("package.json", "{}"),
        (".nvmrc", "22"),
        (".node-version", "22"),
    ]);
    assert!(error(node("{}", &dir)).contains("both pin Node; keep one"));
    let dir = project(&[
        ("package.json", r#"{"packageManager": "npm@10.9.0"}"#),
        (".nvmrc", "22"),
    ]);
    assert!(error(node("{}", &dir)).contains("there's no `package-lock.json`"));
    assert!(node("{ install: false, cache: false }", &dir).is_ok());
    assert!(error(node("{ package_manager: pnpm }", &dir)).contains("remove the parameter"));
    let dir = project(&[
        ("package.json", r#"{"packageManager": "bun@1.1.0"}"#),
        (".nvmrc", "22"),
    ]);
    assert!(error(node("{}", &dir)).contains("doesn't support Bun yet"));
    let dir = project(&[(".nvmrc", "22")]);
    assert!(error(node("{}", &dir)).contains("there's no `package.json` in `.`"));
}

#[test]
fn inputs_cover_the_project_in_its_path() {
    let dir = project(&[
        ("docs/package.json", r#"{"packageManager": "pnpm@9.15.0"}"#),
        ("docs/pnpm-lock.yaml", ""),
        (".nvmrc", "22"),
    ]);
    let inputs = node("{ path: docs }", &dir).unwrap().inputs();
    for input in [
        ".nvmrc",
        "docs/package.json",
        "docs/**/package.json",
        "docs/pnpm-lock.yaml",
        "docs/.npmrc",
    ] {
        assert!(inputs.contains(&input.to_string()), "{input}: {inputs:?}");
    }
}

#[test]
fn without_a_version_file_engines_pins_node() {
    let engines = r#"{"packageManager": "pnpm@9.15.0", "engines": {"node": ">=20 <23"}}"#;
    let dir = project(&[("package.json", engines), ("pnpm-lock.yaml", "")]);
    let module = node("{}", &dir).unwrap();
    assert_eq!(
        module.resolved()["version"],
        serde_json::json!({ "engines": ">=20 <23", "file": "package.json" })
    );
    let steps = summary(&module.expand("github").unwrap().before);
    assert!(
        steps
            .iter()
            .any(|step| step.starts_with("Set up Node")
                && step.contains(r#""node-version":">=20 <23""#)),
        "{steps:?}"
    );
    // A range can't be checked against a CircleCI image.
    let circleci = node_on("{}", &dir, "cimg/node:22.11")
        .unwrap()
        .expand("circleci");
    let message = format!("{:#}", circleci.expect_err("an error"));
    assert!(message.contains("pin a version number"), "{message}");
    let dir = project(&[
        (
            "package.json",
            r#"{"packageManager": "pnpm@9.15.0", "engines": {"node": "22"}}"#,
        ),
        ("pnpm-lock.yaml", ""),
    ]);
    let module = node_on("{}", &dir, "cimg/node:22.11").unwrap();
    assert!(module.expand("circleci").is_ok());

    // A version file wins: it's the exact version, engines the range the package accepts.
    let dir = project(&[
        ("package.json", engines),
        ("pnpm-lock.yaml", ""),
        (".nvmrc", "22\n"),
    ]);
    let module = node("{}", &dir).unwrap();
    assert_eq!(module.resolved()["version"]["file"], ".nvmrc");
}

#[test]
fn yarn_berry_on_circleci_caches_the_global_and_the_project_cache() {
    let dir = project(&[
        ("web/package.json", r#"{"packageManager": "yarn@3.8.0"}"#),
        ("web/yarn.lock", ""),
    ]);
    let expansion = node_on(
        "{ path: web, version: preinstalled }",
        &dir,
        "cimg/base:current",
    )
    .unwrap()
    .expand("circleci")
    .unwrap();
    // Yarn 2 and 3 keep the cache in the project unless `enableGlobalCache` is on.
    assert_eq!(
        summary(&expansion.after),
        [
            "save: node-v1-{{ arch }}-yarn-{{ checksum \"web/yarn.lock\" }} ~/.yarn/berry/cache,web/.yarn/cache"
        ]
    );
}
