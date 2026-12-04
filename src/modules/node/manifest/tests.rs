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
        manifest_inputs(dir.path(), "web").unwrap(),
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
        manifest_inputs(dir.path(), "apps/web").unwrap(),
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
        manifest_inputs(dir.path(), ".").unwrap(),
        ["a/package.json", "b/package.json"]
    );
}

#[test]
fn an_invalid_manifest_is_an_error() {
    let dir = project(&[("package.json", "{ not json")]);
    let error = format!("{:#}", manifest_inputs(dir.path(), ".").unwrap_err());
    assert!(error.contains("`package.json` isn't valid JSON"), "{error}");
}
