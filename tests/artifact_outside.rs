//! Round 5 of #579's review: every upload by a job outside the needed ones must be seen, since
//! any may supply the download. An upload action is matched by owner and repository without
//! case, with its sub-actions and `upload-pages-artifact`, and any local action may upload (the
//! walk that decides whether a job's steps can be placed reads the config alone). Another job's
//! upload name that uses a matrix with an `include`, an `exclude` or a value that isn't a string
//! matches every name: GitHub compares and renders those by rules cigen doesn't model.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::always_runs_warning;

/// `test`'s warning: it needs `build`, which uploads `assets`, downloads `assets` and runs a
/// script; `other` (not needed) runs `other_steps` with `other_extra` keys, and `files` are
/// written too.
fn warning(other_extra: &str, other_steps: &str, files: &[(&str, &str)]) -> Option<String> {
    named("assets", other_extra, other_steps, files)
}

/// [`warning`], with `build` uploading and `test` downloading `artifact`.
fn named(
    artifact: &str,
    other_extra: &str,
    other_steps: &str,
    files: &[(&str, &str)],
) -> Option<String> {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        \
             inputs: ['build/**']\n        steps:\n          - run: sh build/make.sh\n          \
             - uses: actions/upload-artifact@v4\n            with:\n              name: {artifact}\n              \
             path: dist/artifacts.tar.gz\n      other:\n        image: rust:latest\n        \
             inputs: ['other/**']\n{other_extra}        steps:\n          - run: sh other/make.sh\n{other_steps}      \
             test:\n        image: rust:latest\n        inputs: ['src/**']\n        needs: [build]\n        steps:\n          \
             - uses: actions/download-artifact@v4\n            with:\n              name: {artifact}\n              \
             path: ./\n          - run: tar xzf artifacts.tar.gz\n          - run: sh tools/check.sh\n"
        ),
    )
    .write("tools/check.sh", "echo checking\n")
    .write("build/make.sh", "echo building\n")
    .write("other/make.sh", "echo other\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.generate_unless_refused();
    always_runs_warning(&repo)
}

/// An upload step with `uses` and the name `name` (none when empty).
fn upload(uses: &str, name: &str) -> String {
    let name = if name.is_empty() {
        String::new()
    } else {
        format!("              name: {name}\n")
    };
    format!("          - uses: {uses}\n            with:\n{name}              path: dist\n")
}

/// `other`'s matrix of `v` values, with `more` lines under it.
fn matrix(values: &str, more: &str) -> String {
    format!(
        "        github:\n          strategy:\n            matrix:\n              v: [{values}]\n{more}"
    )
}

const COMPOSITE: &str = "runs:\n  using: composite\n  steps:\n    - uses: actions/upload-artifact@v4\n      with:\n        \
                         name: assets\n        path: dist\n";

#[test]
fn every_outside_upload_is_seen() {
    assert_eq!(warning("", "", &[]), None, "baseline");
    let local = "          - uses: ./.github/actions/up\n";
    for (what, steps, files) in [
        (
            "a local composite action",
            local.to_string(),
            vec![(".github/actions/up/action.yml", COMPOSITE)],
        ),
        (
            "a JavaScript local action",
            local.to_string(),
            vec![(
                ".github/actions/up/action.yml",
                "runs:\n  using: node20\n  main: index.js\n",
            )],
        ),
        (
            "upload-artifact/merge",
            upload("actions/upload-artifact/merge@v4", "assets"),
            vec![],
        ),
        (
            "owner and repository in capitals",
            upload("Actions/Upload-Artifact@v4", "assets"),
            vec![],
        ),
        (
            "upload-pages-artifact",
            upload("actions/upload-pages-artifact@v3", "assets"),
            vec![],
        ),
    ] {
        assert!(warning("", &steps, &files).is_some(), "{what}: no warning");
    }
    // A sub-action whose default name cigen doesn't know may upload any name.
    let unknown = upload("actions/upload-artifact/other@v4", "");
    assert!(
        warning("", &unknown, &[]).is_some(),
        "an unknown sub-action"
    );
    // Controls: other names, and merge's and pages' default names, leave it skipping.
    assert_eq!(
        warning("", &upload("actions/upload-artifact/merge@v4", ""), &[]),
        None
    );
    assert_eq!(
        warning("", &upload("actions/upload-pages-artifact@v3", ""), &[]),
        None
    );
    assert_eq!(
        warning("", &upload("Actions/Upload-Artifact@v4", "docs"), &[]),
        None
    );
}

#[test]
fn an_outside_matrix_github_reads_differently_matches_everything() {
    let named = upload("actions/upload-artifact@v4", "o-${{ matrix.v }}");
    for (what, extra) in [
        ("a boolean", matrix("true", "")),
        ("a float", matrix("1.0", "")),
        ("a number", matrix("16", "")),
        (
            "an include",
            matrix(
                "'a'",
                "              include:\n                - v: '0x10'\n",
            ),
        ),
        (
            "an exclude",
            matrix(
                "'a', 'b'",
                "              exclude:\n                - v: 'b'\n",
            ),
        ),
    ] {
        assert!(warning(&extra, &named, &[]).is_some(), "{what}: no warning");
    }
    // A matrix of strings alone expands exactly, and a name with no matrix value is literal.
    assert_eq!(warning(&matrix("'1', a", ""), &named, &[]), None);
    let literal = upload("actions/upload-artifact@v4", "docs");
    assert_eq!(warning(&matrix("true", ""), &literal, &[]), None);
}

/// Round 6: a local action or an unknown sub-action matches every name whatever its inputs,
/// matrix keys match without case, a key the matrix lacks matches everything, and merge's
/// default name supplies a download of it.
#[test]
fn inputs_key_case_and_default_names_are_read_as_github_reads_them() {
    let local = "          - uses: ./.github/actions/up\n            with:\n              name: Upload the build\n";
    let action = "runs:\n  using: node20\n  main: index.js\n";
    assert!(warning("", local, &[(".github/actions/up/action.yml", action)]).is_some());
    let sub = upload("actions/upload-artifact/other@v4", "Upload the build");
    assert!(
        warning("", &sub, &[]).is_some(),
        "a named unknown sub-action"
    );
    // `matrix.OS` reads `os`; `matrix.arch` isn't set.
    let os = |name: &str| upload("actions/upload-artifact@v4", name);
    let by_os =
        "        github:\n          strategy:\n            matrix:\n              os: [assets]\n";
    assert!(
        warning(by_os, &os("${{ matrix.OS }}"), &[]).is_some(),
        "key case"
    );
    assert!(
        warning(by_os, &os("x-${{ matrix.arch }}"), &[]).is_some(),
        "a missing key"
    );
    assert_eq!(warning(by_os, &os("${{ matrix.OS }}-x"), &[]), None);
    let unnamed = upload("actions/upload-artifact/merge@v4", "");
    assert!(
        named("merged-artifacts", "", &unnamed, &[]).is_some(),
        "merge's default"
    );
}

/// Round 7: an `exclude` or `include` entry holding two spellings of one key is two checks on
/// GitHub, so it matches nothing; cigen can't name the needed upload, and `other`'s `b-mac`
/// may be what `test` downloads.
#[test]
fn an_entry_with_two_spellings_of_a_key_is_unnamed() {
    for list in [
        "exclude:\n                - os: linux\n                  OS: mac",
        "include:\n                - os: linux\n                  OS: mac\n                  arch: arm",
    ] {
        let matrix = format!(
            "        github:\n          strategy:\n            matrix:\n              os: [linux, mac]\n              {list}\n"
        );
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        \
                 inputs: ['src/**']\n{matrix}        steps:\n          - run: tar czf a.tar.gz src\n          \
                 - uses: actions/upload-artifact@v4\n            with:\n              name: b-${{{{ matrix.os }}}}\n              \
                 path: a.tar.gz\n      other:\n        image: rust:latest\n        inputs: ['other/**']\n        \
                 steps:\n          - run: tar czf a.tar.gz other\n          - uses: actions/upload-artifact@v4\n            \
                 with:\n              name: b-mac\n              path: a.tar.gz\n      test:\n        image: rust:latest\n        \
                 inputs: ['src/**']\n        needs: [build]\n{matrix}        steps:\n          \
                 - uses: actions/download-artifact@v4\n            with:\n              name: b-${{{{ matrix.os }}}}\n              \
                 path: ./\n          - run: tar xzf a.tar.gz\n          - run: sh tools/check.sh\n"
            ),
        )
        .write("tools/check.sh", "echo checking\n")
        .write("other/x", "x\n")
        .write("src/lib.rs", "pub fn one() {}\n");
        repo.generate_unless_refused();
        assert!(always_runs_warning(&repo).is_some(), "{list}");
    }
}
