use super::*;

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, contents) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }
    dir
}

#[test]
fn manifests_point_at_patches_and_local_packages() {
    let dir = project(&[
        (
            "package.json",
            r#"{
                "devDependencies": { "one": "file:one.tgz" },
                "resolutions": { "lodash": "patch:lodash@npm%3A4.17.21#~/fixes/lodash.patch" },
                "pnpm": { "patchedDependencies": { "left-pad@1.3.0": "my-patches/left-pad.patch" } }
            }"#,
        ),
        (
            "web/package.json",
            r#"{
                "dependencies": {
                    "react": "^19.0.0",
                    "ui": "workspace:*",
                    "vendored": "file:../vendor/vendored-1.0.0.tgz",
                    "shared": "link:../shared",
                    "copied": "file:./lib/copied",
                    "bare": "./bare"
                },
                "overrides": { "foo": { "bar": "file:../vendor/bar.tgz" } }
            }"#,
        ),
        // A linked package's own references are followed.
        (
            "shared/package.json",
            r#"{ "dependencies": { "deep": "file:./deep.tgz" } }"#,
        ),
        ("web/lib/copied/package.json", r#"{ "name": "copied" }"#),
        (
            "pnpm-workspace.yaml",
            "patchedDependencies:\n  chalk: patches-elsewhere/chalk.patch\noverrides:\n  x: link:./tools/x\n",
        ),
    ]);
    assert_eq!(
        manifest_inputs(dir.path(), "web").unwrap().patterns,
        [
            "/one.tgz",
            "fixes/lodash.patch",
            "my-patches/left-pad.patch",
            "patches-elsewhere/chalk.patch",
            "shared/deep.tgz",
            "shared/package.json",
            "tools/x/package.json",
            "vendor/bar.tgz",
            "vendor/vendored-1.0.0.tgz",
            "web/bare",
            "web/lib/copied",
        ]
    );
}

#[test]
fn a_project_root_patch_is_looked_for_in_every_folder_above() {
    let dir = project(&[(
        "apps/web/package.json",
        r#"{ "resolutions": { "a": "patch:a@npm%3A1.0.0#~/.yarn/patches/a.patch" } }"#,
    )]);
    assert_eq!(
        manifest_inputs(dir.path(), "apps/web").unwrap().patterns,
        [
            ".yarn/patches/a.patch",
            "apps/.yarn/patches/a.patch",
            "apps/web/.yarn/patches/a.patch",
        ]
    );
}

#[test]
fn a_reference_outside_the_project_is_an_error() {
    for spec in [
        "file:../../elsewhere",
        "link:/opt/lib",
        "~/lib",
        "file:$HOME/x",
        "C:/x",
        "c:x",
        "file:D:/lib",
    ] {
        let dir = project(&[(
            "package.json",
            &format!(r#"{{ "dependencies": {{ "x": "{spec}" }} }}"#),
        )]);
        let error = format!("{:#}", manifest_inputs(dir.path(), ".").unwrap_err());
        assert!(
            error.contains("isn't a plain path inside the project")
                && error.contains("dependencies.x"),
            "{spec}: {error}"
        );
    }
}

/// npm reads only `~/` as a path (the home directory); `~1.2.3` is a tilde range from the
/// registry, which adds no input and is no error.
#[test]
fn a_tilde_range_is_a_registry_range_not_a_path() {
    for spec in ["~1.2.3", "~22.3.0", "~1.2", "~", "^1.0.0 || ~2.1.0"] {
        let dir = project(&[(
            "package.json",
            &format!(r#"{{ "dependencies": {{ "x": "{spec}" }} }}"#),
        )]);
        let inputs =
            manifest_inputs(dir.path(), ".").unwrap_or_else(|error| panic!("{spec}: {error:#}"));
        assert!(inputs.patterns.is_empty(), "{spec}: {:?}", inputs.patterns);
    }
}

#[test]
fn local_packages_that_point_at_each_other_are_read_once() {
    let dir = project(&[
        ("package.json", r#"{ "dependencies": { "a": "link:a" } }"#),
        (
            "a/package.json",
            r#"{ "dependencies": { "b": "link:../b" } }"#,
        ),
        (
            "b/package.json",
            r#"{ "dependencies": { "a": "link:../a" } }"#,
        ),
    ]);
    assert_eq!(
        manifest_inputs(dir.path(), ".").unwrap().patterns,
        ["a/package.json", "b/package.json"]
    );
}

#[test]
fn an_invalid_manifest_is_an_error() {
    let dir = project(&[("package.json", "{ not json")]);
    let error = format!("{:#}", manifest_inputs(dir.path(), ".").unwrap_err());
    assert!(error.contains("`package.json` isn't valid JSON"), "{error}");
}

#[test]
fn only_manifests_the_install_reads_are_strict() {
    // Not workspace members: a fixture that isn't valid JSON, or points outside the project, is
    // left alone (it's hashed as a `package.json` either way).
    let dir = project(&[
        (
            "package.json",
            r#"{ "workspaces": ["packages/*", "!packages/skip"] }"#,
        ),
        ("test/fixtures/bad/package.json", "{ not json"),
        (
            "test/fixtures/outside/package.json",
            r#"{ "dependencies": { "x": "file:../../../../x" } }"#,
        ),
        (
            "node_modules/foo/package.json",
            r#"{ "dependencies": { "x": "file:/opt/x" } }"#,
        ),
        ("packages/skip/package.json", "{ not json"),
        (
            "test/fixtures/in/package.json",
            r#"{ "dependencies": { "v": "file:./v.tgz" } }"#,
        ),
        ("test/fixtures/in/v.tgz", "tarball"),
    ]);
    let found = manifest_inputs(dir.path(), ".").unwrap();
    assert_eq!(found.patterns, ["test/fixtures/in/v.tgz"]);
    assert_eq!(found.problems, Vec::<String>::new());

    // A workspace member is read by the install, so it's strict.
    for workspace in [
        ("package.json", r#"{ "workspaces": ["packages/*"] }"#),
        (
            "package.json",
            r#"{ "workspaces": { "packages": ["packages/**"] } }"#,
        ),
        ("pnpm-workspace.yaml", "packages:\n  - 'packages/*'\n"),
    ] {
        let dir = project(&[workspace, ("packages/a/package.json", "{ not json")]);
        let error = format!("{:#}", manifest_inputs(dir.path(), ".").unwrap_err());
        assert!(
            error.contains("`packages/a/package.json` isn't valid JSON"),
            "{error}"
        );
    }
}

#[test]
fn a_member_under_path_is_read() {
    let dir = project(&[
        ("pnpm-workspace.yaml", "packages: ['packages/*']\n"),
        ("package.json", "{}"),
        (
            "packages/ui/package.json",
            r#"{ "dependencies": { "v": "file:../../vendor/v.tgz" } }"#,
        ),
        ("vendor/v.tgz", "tarball"),
    ]);
    assert_eq!(
        manifest_inputs(dir.path(), ".").unwrap().patterns,
        ["vendor/v.tgz"]
    );
}

#[test]
fn what_cigen_cant_hash_is_a_problem() {
    let dir = project(&[(
        "package.json",
        r#"{
            "dependencies": {
                "missing": "file:./vendor/missing.tgz",
                "odd": "patch:odd@npm%3A1.0.0"
            }
        }"#,
    )]);
    let found = manifest_inputs(dir.path(), ".").unwrap();
    assert_eq!(found.problems.len(), 2, "{:?}", found.problems);
    assert!(
        found.problems[1].contains("`vendor/missing.tgz`, which `dependencies.missing` in `package.json` names, isn't a file git tracks"),
        "{:?}",
        found.problems
    );
    assert!(
        found.problems[0].contains(
            "`dependencies.odd: patch:odd@npm%3A1.0.0` in `package.json`, which cigen can't read"
        ),
        "{:?}",
        found.problems
    );
}

#[test]
fn overrides_and_catalogs_point_at_files_too() {
    let dir = project(&[
        (
            "package.json",
            r#"{ "pnpm": { "overrides": { "a": "file:./vendor/a.tgz" } } }"#,
        ),
        (
            "pnpm-workspace.yaml",
            "catalog:\n  b: file:./vendor/b.tgz\ncatalogs:\n  legacy:\n    c: link:./vendor/c\n",
        ),
        ("vendor/a.tgz", "a"),
        ("vendor/b.tgz", "b"),
        ("vendor/c/package.json", "{}"),
    ]);
    assert_eq!(
        manifest_inputs(dir.path(), ".").unwrap().patterns,
        ["vendor/a.tgz", "vendor/b.tgz", "vendor/c/package.json"]
    );
}

#[test]
fn the_project_root_is_inside_the_project() {
    let dir = project(&[
        ("package.json", r#"{ "name": "root" }"#),
        (
            "packages/a/package.json",
            r#"{ "dependencies": { "root": "link:../..", "self": "file:." } }"#,
        ),
    ]);
    let found = manifest_inputs(dir.path(), "packages/a").unwrap();
    assert!(
        found.patterns.contains(&"/package.json".to_string()),
        "{found:?}"
    );
    assert!(
        found.patterns.contains(&"packages/a".to_string()),
        "{found:?}"
    );
}

/// A package the install links is read as strictly as the manifest that links it: read
/// leniently, a file it names that git doesn't track would be skipped silently, and the job
/// would skip after that file changed.
#[test]
fn a_followed_package_is_read_strictly() {
    let linked = r#"{ "dependencies": { "lib": "link:../lib" } }"#;
    let dir = project(&[
        ("web/package.json", linked),
        (
            "lib/package.json",
            r#"{ "dependencies": { "d": "file:./d.tgz" } }"#,
        ),
    ]);
    let found = manifest_inputs(dir.path(), "web").unwrap();
    assert!(
        found.problems.iter().any(|problem| problem
            .starts_with("`lib/d.tgz`, which `dependencies.d` in `lib/package.json` names")),
        "{:?}",
        found.problems
    );
    let dir = project(&[
        ("web/package.json", linked),
        ("lib/package.json", "{ not json"),
    ]);
    let error = format!("{:#}", manifest_inputs(dir.path(), "web").unwrap_err());
    assert!(
        error.contains("`lib/package.json` isn't valid JSON"),
        "{error}"
    );
}
