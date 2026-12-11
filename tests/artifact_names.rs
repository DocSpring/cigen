//! Round 2 of #579's review: an artifact's name is compared as the literal names it takes, never
//! as text. `build-${{ matrix.os }}` names different artifacts in different jobs, so a download
//! is trusted only when each name it takes with its own matrix is one a needed job uploads with
//! its own literal matrix. A job outside the needed ones that may replace the artifact
//! (`overwrite: true`, an `upload-artifact` before v4), or a command that names the archive
//! before it's extracted, makes it a write cigen can't name.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::always_runs_warning;

/// A matrix of `os` values, as a job's `github:` block.
fn matrix(values: &str) -> String {
    format!(
        "        github:\n          strategy:\n            matrix:\n              os: [{values}]\n"
    )
}

/// A job `id` that uploads `name` (one archive) with `uses`, `extra` keys and `with` lines.
fn uploader(id: &str, extra: &str, uses: &str, name: &str, with: &str) -> String {
    format!(
        "      {id}:\n        image: rust:latest\n        inputs: ['{id}/**']\n{extra}        steps:\n          \
         - run: sh {id}/make.sh\n          - uses: {uses}\n            with:\n              name: {name}\n              \
         path: dist/artifacts.tar.gz\n{with}"
    )
}

/// The `test` job's warning: it needs `build`, has `extra` keys, downloads `name` into the root,
/// runs `extract` and then the script; `jobs` are the other jobs.
fn warning(jobs: &str, extra: &str, name: &str, extract: &str) -> Option<String> {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n{jobs}      test:\n        image: rust:latest\n        \
             inputs: ['src/**']\n        needs: [build]\n{extra}        steps:\n          \
             - uses: actions/download-artifact@v4\n            with:\n              name: {name}\n              \
             path: ./\n          - run: {extract}\n          - run: sh tools/check.sh\n"
        ),
    )
    .write("tools/check.sh", "echo checking\n")
    .write("build/make.sh", "echo building\n")
    .write("other/make.sh", "echo other\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate_unless_refused();
    always_runs_warning(&repo)
}

const UPLOAD: &str = "actions/upload-artifact@v4";
const BY_OS_ARCH: &str = "build-${{ matrix.os }}-${{ matrix.arch }}";
const OS_ARCH_INCLUDE_MAC: &str = "        github:\n          strategy:\n            matrix:\n              os: [linux]\n              \
                                   arch: [x64]\n              include:\n                - os: mac\n                  arch: arm\n";
const OS_ARCH_INCLUDE_WIN: &str = "        github:\n          strategy:\n            matrix:\n              os: [linux]\n              \
                                   arch: [x64]\n              include:\n                - os: win\n";
const MAC_X64: &str = "        github:\n          strategy:\n            matrix:\n              os: [mac]\n              arch: [x64]\n";
/// Keys of the upload step itself, after its `with:` block.
const STEP_IF: &str = "            if: failure()\n";
const STEP_COE: &str = "            continue-on-error: true\n";
const EXTRACT: &str = "tar xzf artifacts.tar.gz";

#[test]
fn names_that_expand_to_a_needed_upload_leave_the_job_skipping() {
    let both = matrix("linux, mac");
    let by_os = uploader("build", &both, UPLOAD, "build-${{ matrix.os }}", "");
    assert_eq!(
        warning(&by_os, &both, "build-${{ matrix.os }}", EXTRACT),
        None
    );
    // An `include` entry's value makes a combination of its own.
    let include = "        github:\n          strategy:\n            matrix:\n              os: [linux]\n              \
                   include:\n                - os: mac\n";
    let included = uploader("build", include, UPLOAD, "build-${{ matrix.os }}", "");
    assert_eq!(warning(&included, "", "build-mac", EXTRACT), None);
    let by_sha = uploader("build", "", UPLOAD, "app-${{ github.sha }}", "");
    assert_eq!(warning(&by_sha, "", "app-${{github.sha}}", EXTRACT), None);
    // Another job's upload of a name the download can't take leaves it trusted.
    let other = uploader("other", "", UPLOAD, "assets-docs", "");
    let jobs = format!("{}{other}", uploader("build", "", UPLOAD, "assets", ""));
    assert_eq!(warning(&jobs, "", "assets", EXTRACT), None);
}

#[test]
fn names_that_may_be_another_jobs_artifact_are_unnamed() {
    let linux = matrix("linux");
    let both = matrix("linux, mac");
    let by_os = uploader("build", &linux, UPLOAD, "build-${{ matrix.os }}", "");
    let assets = uploader("build", "", UPLOAD, "assets", "");
    let exclude = "        github:\n          strategy:\n            matrix:\n              os: [linux, mac]\n              \
                   exclude:\n                - os: mac\n";
    let overwrite = "              overwrite: true\n";
    for (what, jobs, extra, name) in [
        // `build` uploads only build-linux; `test` (mac) downloads build-mac, which `other`
        // uploads.
        (
            "a name the needed job's matrix never takes",
            format!("{by_os}{}", uploader("other", "", UPLOAD, "build-mac", "")),
            both.clone(),
            "build-${{ matrix.os }}",
        ),
        (
            "an expression cigen can't expand",
            uploader("build", "", UPLOAD, "build-${{ env.OS }}", ""),
            String::new(),
            "build-${{ env.OS }}",
        ),
        // `exclude` drops build-mac, which `other` uploads.
        (
            "a needed matrix with `exclude`",
            format!(
                "{}{}",
                uploader("build", exclude, UPLOAD, "build-${{ matrix.os }}", ""),
                uploader("other", "", UPLOAD, "build-mac", "")
            ),
            String::new(),
            "build-mac",
        ),
        // GitHub runs the include as a combination of its own (mac-arm): build-mac-x64 is
        // `other`'s.
        (
            "an include that fits no combination",
            format!(
                "{}{}",
                uploader("build", OS_ARCH_INCLUDE_MAC, UPLOAD, BY_OS_ARCH, ""),
                uploader("other", "", UPLOAD, "build-mac-x64", "")
            ),
            MAC_X64.to_string(),
            BY_OS_ARCH,
        ),
        // The include sets no arch: GitHub names it build-win-.
        (
            "an include without every key",
            format!(
                "{}{}",
                uploader("build", OS_ARCH_INCLUDE_WIN, UPLOAD, BY_OS_ARCH, ""),
                uploader("other", "", UPLOAD, "build-win-x64", "")
            ),
            String::new(),
            "build-win-x64",
        ),
        (
            "a needed upload with `if:`",
            format!(
                "{}{}",
                uploader("build", "", UPLOAD, "assets", STEP_IF),
                uploader("other", "", UPLOAD, "assets", "")
            ),
            String::new(),
            "assets",
        ),
        (
            "a needed upload with `continue-on-error`",
            format!(
                "{}{}",
                uploader("build", "", UPLOAD, "assets", STEP_COE),
                uploader("other", "", UPLOAD, "assets", "")
            ),
            String::new(),
            "assets",
        ),
        (
            "a needed job with `continue-on-error`",
            format!(
                "{}{}",
                uploader(
                    "build",
                    "        github:\n          continue-on-error: true\n",
                    UPLOAD,
                    "assets",
                    ""
                ),
                uploader("other", "", UPLOAD, "assets", "")
            ),
            String::new(),
            "assets",
        ),
        // The needed job may upload nothing (skipped, or its upload skipped by an `if:`) while
        // `other` uploads the name with no conflict.
        (
            "a plain v4 upload of the name in another job",
            format!("{assets}{}", uploader("other", "", UPLOAD, "assets", "")),
            String::new(),
            "assets",
        ),
        (
            "another job's upload of the name in another case",
            format!("{assets}{}", uploader("other", "", UPLOAD, "Assets", "")),
            String::new(),
            "assets",
        ),
        (
            "a capitalised download another job uploads in lower case",
            format!(
                "{}{}",
                uploader("build", "", UPLOAD, "Assets", ""),
                uploader("other", "", UPLOAD, "assets", "")
            ),
            String::new(),
            "Assets",
        ),
        // GitHub's `==` ignores case: `exclude: mac` drops `Mac`, so build-Mac is `other`'s.
        (
            "an exclude in another case",
            format!(
                "{}{}",
                uploader(
                    "build",
                    &exclude.replace("[linux, mac]", "[linux, Mac]"),
                    UPLOAD,
                    "build-${{ matrix.os }}",
                    ""
                ),
                uploader("other", "", UPLOAD, "build-Mac", "")
            ),
            String::new(),
            "build-Mac",
        ),
        // A downloader that runs whatever its needs did, with `build` failed or skipped.
        (
            "an `if: always()` downloader",
            format!("{assets}{}", uploader("other", "", UPLOAD, "assets", "")),
            "        github:\n          if: always()\n".to_string(),
            "assets",
        ),
        (
            "`overwrite: true` in another job",
            format!(
                "{assets}{}",
                uploader("other", "", UPLOAD, "assets", overwrite)
            ),
            String::new(),
            "assets",
        ),
        (
            "upload-artifact v3 in another job",
            format!(
                "{assets}{}",
                uploader("other", "", "actions/upload-artifact@v3", "assets", "")
            ),
            String::new(),
            "assets",
        ),
        // GitHub matches the action and its inputs in any case (#668): another job's capitalised
        // `Name` is the name it uploads.
        (
            "another job's capitalised `Name`",
            format!(
                "{assets}      other:\n        image: rust:latest\n        inputs: ['other/**']\n        \
                 steps:\n          - run: sh other/make.sh\n          - uses: Actions/Upload-Artifact@v4\n            \
                 with:\n              Name: assets\n              Path: dist/artifacts.tar.gz\n"
            ),
            String::new(),
            "assets",
        ),
        (
            "another job's name cigen can't expand, with `overwrite`",
            format!(
                "{assets}{}",
                uploader("other", "", UPLOAD, "${{ env.NAME }}", overwrite)
            ),
            String::new(),
            "assets",
        ),
    ] {
        assert!(
            warning(&jobs, &extra, name, EXTRACT).is_some(),
            "{what}: no warning"
        );
    }
}

#[test]
fn an_archive_another_command_names_first_is_unnamed() {
    let assets = uploader("build", "", UPLOAD, "assets", "");
    for extract in [
        "az storage blob download -f artifacts.tar.gz && tar xzf artifacts.tar.gz",
        "az storage blob download -f ./artifacts.tar.gz\n          - run: tar xzf artifacts.tar.gz",
        // After a change of directory, in a nested shell too.
        "cd src; bash -c 'tar xzf artifacts.tar.gz'",
    ] {
        assert!(
            warning(&assets, "", "assets", extract).is_some(),
            "{extract}: no warning"
        );
    }
}
