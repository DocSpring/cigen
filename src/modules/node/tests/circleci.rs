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

/// On CircleCI every branch saves under a key the lockfile names, so `"*"` means nothing there.
#[test]
fn every_branch_is_refused_on_circleci() {
    let dir = project(PNPM);
    let every = node_on("{ save_branch: '*' }", &dir, "cimg/node:22.11.0").unwrap();
    let error = every.expand("circleci").unwrap_err().to_string();
    assert!(
        error.contains("`save_branch: \"*\"` is for GitHub Actions"),
        "{error}"
    );
    assert!(every.expand("github").is_ok());
    let trunk = node_on("{ save_branch: trunk }", &dir, "cimg/node:22.11.0").unwrap();
    assert!(trunk.expand("circleci").is_ok());
}

#[test]
fn circleci_needs_an_image_tag_with_an_exact_node_the_pin_takes_in() {
    let dir = project(PNPM);
    let error = |image: &str| {
        format!(
            "{:#}",
            node_on("{}", &dir, image)
                .unwrap()
                .expand("circleci")
                .unwrap_err()
        )
    };
    for image in [
        "cimg/node:22.11.0",
        "node:22.11.0-bookworm",
        "cimg/node:22.11.0-browsers",
        // A digest pins the image, so its tag only has to match.
        "node:22-bookworm@sha256:0123abcd",
    ] {
        assert!(
            node_on("{}", &dir, image)
                .unwrap()
                .expand("circleci")
                .is_ok(),
            "{image}"
        );
    }
    // `.nvmrc` says `22`, and a `22` tag moves to each new 22.x release under the same text.
    for image in ["node:22-bookworm", "cimg/node:22", "cimg/node:22.11"] {
        let message = error(image);
        assert!(
            message.contains("moves to each new release"),
            "{image}: {message}"
        );
        assert!(
            message.contains(":22.<minor>.<patch>"),
            "{image}: {message}"
        );
    }
    // The suggestion keeps the image's variant.
    let message = error("node:20.18.0-alpine");
    assert!(
        message.contains("`node:22.<minor>.<patch>-alpine`"),
        "{message}"
    );
    let message = error("cimg/node:20.18.0");
    assert!(message.contains("doesn't have Node `22`"), "{message}");
    // GitHub doesn't care about the image.
    let wrong = node_on("{}", &dir, "cimg/node:20.18.0").unwrap();
    assert!(wrong.expand("github").is_ok());
    let message = error("ruby:3.4");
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

/// A range pin (`version:`, or `engines.node`) takes any exact tag within it, a digest-pinned
/// line wholly within it, and refuses a moving tag as moving.
#[test]
fn circleci_checks_an_image_tag_against_a_range_pin() {
    let dir = project(&[
        ("package.json", r#"{"packageManager": "pnpm@9.15.0"}"#),
        ("pnpm-lock.yaml", ""),
    ]);
    let check = |pin: &str, image: &str| {
        node_on(&format!("{{ version: '{pin}' }}"), &dir, image)
            .unwrap()
            .expand("circleci")
            .map(|_| ())
            .map_err(|error| format!("{error:#}"))
    };
    for pin in ["^22", "22.x", ">=20 <23"] {
        assert!(check(pin, "cimg/node:22.11.0").is_ok(), "{pin}");
        assert!(
            check(pin, "cimg/node:22@sha256:0123abcd").is_ok(),
            "{pin}: a digest pins the image"
        );
        let error = check(pin, "cimg/node:22").unwrap_err();
        assert!(
            error.contains("moves to each new release"),
            "{pin}: {error}"
        );
        let error = check(pin, "cimg/node:24.1.0").unwrap_err();
        assert!(error.contains("doesn't have Node"), "{pin}: {error}");
    }
    // A line that strays outside the pin: moving without a digest, outside it with one.
    let error = check("^22.11", "cimg/node:22").unwrap_err();
    assert!(error.contains("moves to each new release"), "{error}");
    let error = check("^22.11", "cimg/node:22@sha256:0123abcd").unwrap_err();
    assert!(error.contains("doesn't have Node"), "{error}");
    // An exact pin: only that release, and a moving tag that includes it is moving.
    assert!(check("22.11.0", "node:22.11.0-alpine").is_ok());
    let error = check("22.11.0", "node:22-alpine").unwrap_err();
    assert!(error.contains("moves to each new release"), "{error}");
    assert!(error.contains("`node:22.11.0-alpine`"), "{error}");
    // An exact prerelease pin: its `-rc.1` is the version, not a variant.
    assert!(check("25.0.0-rc.1", "node:25.0.0-rc.1").is_ok());
    assert!(check("25.0.0-rc.1", "node:25.0.0-rc.1-alpine").is_ok());
    let error = check("25.0.0-rc.1", "node:25.0.0-rc.2").unwrap_err();
    assert!(error.contains("doesn't have Node"), "{error}");
}
