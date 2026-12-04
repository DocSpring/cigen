//! The node module's CircleCI steps: Node from the image, Corepack and the cache.
use super::*;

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
