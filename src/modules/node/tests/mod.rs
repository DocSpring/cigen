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
            job: "test",
            hashed: false,
            env: Vec::new(),
            default_branch: "main",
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

const PNPM: &[(&str, &str)] = &[
    (
        "package.json",
        r#"{"packageManager": "pnpm@9.15.0+sha512.abc"}"#,
    ),
    ("pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
    (".nvmrc", "22\n"),
];

mod cache;
mod circleci;
mod given;
mod hashed;
mod tool_versions;
mod yarn1;

#[test]
fn pnpm_on_github() {
    let dir = project(PNPM);
    let expansion = node("{}", &dir).unwrap().expand("github").unwrap();
    let before = summary(&expansion.before);
    assert_eq!(before[0], format!("Install pnpm: {PNPM_SETUP} {{}}"));
    // setup-node's own cache saves on every ref, so it's off; `cache.rs` tests the module's.
    assert_eq!(
        before[1],
        format!(
            "Set up Node: {SETUP_NODE} {{\"check-latest\":true,\"node-version-file\":\".nvmrc\",\"package-manager-cache\":false}}"
        )
    );
    assert_eq!(
        before[4],
        "Install dependencies: pnpm install --frozen-lockfile"
    );
    assert!(expansion.after.is_empty());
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
                "Set up Node: {SETUP_NODE} {{\"check-latest\":true,\"node-version-file\":\"web/.node-version\",\"package-manager-cache\":false}}"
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
            before[4],
            format!("Install dependencies: yarn install {install}")
        );
    }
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
        ("package.json", r#"{"packageManager": "npm@10.9.0"}"#),
        ("package-lock.json", "{}"),
        (".nvmrc", "22"),
        (".node-version", "20"),
    ]);
    assert!(error(node("{}", &dir)).contains(
        "`.nvmrc` pins Node `22` but `.node-version` pins `20`; setup-node reads `.nvmrc`, so change \
         `.node-version` to `22` (or delete it)"
    ));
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
        steps.iter().any(|step| step.starts_with("Set up Node")
            && step.contains(r#""node-version":">=20 <23""#)
            && step.contains(r#""check-latest":true"#)),
        "{steps:?}"
    );
    // On CircleCI, the image's exact version must be one the range takes in.
    for (image, ok) in [
        ("cimg/node:22.11.0", true),
        ("cimg/node:20.18.0", true),
        ("cimg/node:23.0.0", false),
        ("cimg/node:22.11", false),
    ] {
        let circleci = node_on("{}", &dir, image).unwrap().expand("circleci");
        assert_eq!(circleci.is_ok(), ok, "{image}");
    }
    let dir = project(&[
        (
            "package.json",
            r#"{"packageManager": "pnpm@9.15.0", "engines": {"node": "22"}}"#,
        ),
        ("pnpm-lock.yaml", ""),
    ]);
    let module = node_on("{}", &dir, "cimg/node:22.11.0").unwrap();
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

/// #368: an `.nvmrc` and a `.node-version` that name the same version (a leading `v` aside) are
/// both kept, as nvm and fnm users each need one, and both are hashed. setup-node reads `.nvmrc`.
#[test]
fn version_files_that_agree_are_both_hashed() {
    for (nvmrc, node_version) in [("v24.22.3", "v24.22.3"), ("22", "v22")] {
        let dir = project(&[
            ("package.json", r#"{"packageManager": "npm@10.9.0"}"#),
            ("package-lock.json", "{}"),
            (".nvmrc", nvmrc),
            (".node-version", node_version),
        ]);
        let module = node("{}", &dir).unwrap();
        let inputs = module.inputs();
        assert!(inputs.contains(&".nvmrc".to_string()), "{inputs:?}");
        assert!(inputs.contains(&".node-version".to_string()), "{inputs:?}");
        let resolved = module.resolved();
        assert_eq!(resolved["version"]["file"], ".nvmrc", "{resolved}");
        assert_eq!(
            resolved["version"]["also"][0], ".node-version",
            "{resolved}"
        );
    }
}
