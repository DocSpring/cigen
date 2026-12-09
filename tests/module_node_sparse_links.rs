//! A local package reached through a tracked link a sparse checkout left out: the node module
//! read links from disk only, so a left-out link looked like no path at all. The package it
//! leads to was never followed, and the local packages that one names weren't hashed: a change
//! to them didn't rerun the job in a sparse checkout, though it did in a full one.
#![cfg(unix)]

mod support;

use std::os::unix::fs::symlink;
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, git, serve};

fn origin() -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - node: { path: web }\ninputs: \"web/src/**\"\nsteps:\n  - run: cd web && pnpm test\n",
        )
        .write(".nvmrc", "22\n")
        .write(
            "web/package.json",
            "{\"packageManager\": \"pnpm@9.15.0\", \"dependencies\": {\"@scope/api\": \"link:../links/api\"}}\n",
        )
        .write("web/pnpm-lock.yaml", "lockfileVersion: '9.0'\n")
        .write("web/src/index.js", "export const one = 1;\n")
        .write(
            "packages/api/package.json",
            "{\"name\": \"@scope/api\", \"dependencies\": {\"@scope/lib\": \"file:../lib\"}}\n",
        )
        .write("packages/lib/package.json", "{\"name\": \"@scope/lib\"}\n")
        .write("packages/lib/index.js", "export const a = 1;\n");
    std::fs::create_dir_all(origin.path().join("links")).unwrap();
    symlink("../packages/api", origin.path().join("links/api")).unwrap();
    serve(&origin);
    origin.commit("initial");
    origin
}

/// `cigen hash --job test` in `dir`.
fn hash(dir: &Path) -> String {
    let output = support::cigen()
        .current_dir(dir)
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The full and sparse hashes (the sparse checkout leaves `links/` and `packages/` out), which
/// must agree.
fn both(origin: &FixtureRepo) -> String {
    let full = PartialClone::new(origin, &["/*"], false);
    let sparse = PartialClone::new(origin, &["/.cigen/", "/web/"], true);
    assert!(!sparse.path().join("links/api").exists());
    let full_hash = hash(&full.path());
    assert_eq!(full_hash, hash(&sparse.path()), "full and sparse");
    full_hash
}

#[test]
fn a_package_the_linked_one_names_moves_the_sparse_hash() {
    let origin = origin();
    let before = both(&origin);
    std::fs::write(
        origin.path().join("packages/lib/package.json"),
        "{\"name\": \"changed\"}\n",
    )
    .unwrap();
    git(origin.path(), &["add", "--all"]);
    origin.commit("change lib");
    assert_ne!(before, both(&origin));
}
