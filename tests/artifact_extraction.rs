//! #512 and #579's review: a job that downloads an artifact a needed job uploads, by exactly that
//! name, and extracts the one archive the upload holds, writes only what the needed job built,
//! whose hash is in this one's, so a later step stays readable. An archive from anywhere else,
//! an artifact no needed job uploads, a `pattern:` or a missing name is still a write cigen
//! can't name.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::always_runs_warning;

/// `build` uploads `assets` (one archive), `zipped` and `folder` (a directory); `other`, which
/// `test` doesn't need, uploads `others`; `mid` needs `build`. `build` and `test` hash different
/// inputs.
fn repo(needs: bool, steps: &str) -> FixtureRepo {
    repo_needing(if needs { "[build]" } else { "" }, steps)
}

/// As [`repo`], `test` needing `needs` (`[mid]`; none when empty), with `mid` needing `build`.
fn repo_needing(needs: &str, steps: &str) -> FixtureRepo {
    let needs = if needs.is_empty() {
        String::new()
    } else {
        format!("        needs: {needs}\n")
    };
    let upload = |name: &str, path: &str| {
        format!(
            "          - uses: actions/upload-artifact@v4\n            with:\n              name: {name}\n\
             \x20             path: {path}\n"
        )
    };
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        \
             inputs: ['build/**']\n        steps:\n          - run: sh build/make.sh\n{}{}{}      other:\n        \
             image: rust:latest\n        inputs: ['other/**']\n        steps:\n          - run: sh other/make.sh\n{}      \
             mid:\n        image: rust:latest\n        inputs: ['mid/**']\n        needs: [build]\n        steps:\n          - run: echo mid\n      \
             test:\n        image: rust:latest\n        inputs: ['src/**']\n{needs}        steps:\n{steps}",
            upload("assets", "dist/artifacts.tar.gz"),
            upload("zipped", "out/artifacts.zip"),
            upload("folder", "out/bundle"),
            upload("others", "other/evil.tar.gz"),
        ),
    )
    .write("tools/check.sh", "echo checking\n")
    .write("build/make.sh", "echo building\n")
    .write("other/make.sh", "echo other\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate_unless_refused();
    repo
}

fn warning(needs: bool, steps: &str) -> Option<String> {
    always_runs_warning(&repo(needs, steps))
}

/// A download of artifact `name` into `path`, `extract` and then a step running the script.
fn steps(name: &str, path: &str, with: &str, extract: &str) -> String {
    format!(
        "          - uses: actions/download-artifact@v4\n            with:\n{name}{path}{with}          \
         - run: {extract}\n          - run: sh tools/check.sh\n"
    )
}

const ASSETS: &str = "              name: assets\n";
const ROOT: &str = "              path: ./\n";

#[test]
fn extracting_a_needed_jobs_archive_leaves_the_job_skipping() {
    let zipped = "              name: zipped\n";
    for (name, path, extract) in [
        (ASSETS, ROOT, "tar xvzf artifacts.tar.gz"),
        (ASSETS, ROOT, "tar -xzf ./artifacts.tar.gz"),
        (ASSETS, ROOT, "tar --extract --file=artifacts.tar.gz"),
        (ASSETS, ROOT, "tar -xzf artifacts.tar.gz -C out"),
        (zipped, "", "unzip -q artifacts.zip"),
        (zipped, "", "unzip -o artifacts.zip -d out"),
        (
            ASSETS,
            "              path: dist\n",
            "tar xzf dist/artifacts.tar.gz",
        ),
        (
            ASSETS,
            "              path: dist\n",
            "tar xzf ./dist/artifacts.tar.gz",
        ),
    ] {
        let steps = steps(name, path, "", extract);
        assert_eq!(warning(true, &steps), None, "{extract}");
    }
}

#[test]
fn other_archives_and_artifacts_are_still_unnamed() {
    let others = "              name: others\n";
    for (needs, name, with, extract) in [
        // Not where the artifact lands.
        (
            true,
            ASSETS,
            "              path: dist\n",
            "tar xzf artifacts.tar.gz",
        ),
        // Another archive beside it, from a downloader cigen doesn't know, or a second `-f`.
        (
            true,
            ASSETS,
            ROOT,
            "az storage blob download -f a.tgz && tar xzf a.tgz",
        ),
        (true, ASSETS, ROOT, "tar xzf a.tgz"),
        (true, ASSETS, ROOT, "tar -xf artifacts.tar.gz -f a.tgz"),
        (true, ASSETS, ROOT, "unzip -d artifacts.tar.gz a.zip"),
        // From another run, a job that needs none, a job this one doesn't need, a pattern, or
        // with no name.
        (
            true,
            ASSETS,
            "              run-id: 1\n",
            "tar xzf artifacts.tar.gz",
        ),
        (false, ASSETS, ROOT, "tar xzf artifacts.tar.gz"),
        (true, others, ROOT, "tar xzf evil.tar.gz"),
        (true, others, ROOT, "echo downloaded"),
        // An upload of a directory, whose files land in the download's.
        (true, "              name: folder\n", ROOT, "tar xf bundle"),
        (
            true,
            "",
            "              pattern: assets*\n",
            "tar xzf artifacts.tar.gz",
        ),
        (true, "", ROOT, "tar xzf artifacts.tar.gz"),
        // Not from the root.
        (true, ASSETS, ROOT, "cd src && tar xzf artifacts.tar.gz"),
        (
            true,
            ASSETS,
            "              pattern: '*'\n",
            "tar xzf artifacts.tar.gz",
        ),
        (
            true,
            ASSETS,
            "              path: ./\n          - run: tar xzf artifacts.tar.gz\n            working-directory: src\n",
            "echo extracted",
        ),
        // An archive this job wrote first, in a step of its own or the same one.
        (
            true,
            ASSETS,
            ROOT,
            "cp src/lib.rs artifacts.tar.gz\n          - run: tar xzf artifacts.tar.gz",
        ),
        (
            true,
            ASSETS,
            ROOT,
            "cp src/lib.rs artifacts.tar.gz && tar xzf artifacts.tar.gz",
        ),
        // Outside the project, which a cache may have restored, or a path cigen can't read.
        (true, ASSETS, ROOT, "tar xzf /tmp/artifacts.tar.gz"),
        (true, ASSETS, ROOT, "tar xzf \"$ARCHIVE\""),
        (true, ASSETS, ROOT, "tar xzf *.tar.gz"),
        (true, ASSETS, ROOT, "tar xzf ../artifacts.tar.gz"),
    ] {
        let steps = steps(name, "", with, extract);
        assert!(
            warning(needs, &steps).is_some(),
            "{extract} ({name}{with}): no warning"
        );
    }
}

/// The trust rests on the needed job's hash: a change to what `build` reads changes `test`'s.
#[test]
fn a_change_the_needed_job_reads_runs_the_dependent() {
    let repo = repo(true, &steps(ASSETS, ROOT, "", "tar xzf artifacts.tar.gz"));
    let hash = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    repo.commit("a job");
    let before = hash();
    assert_eq!(before, hash(), "test always runs");
    std::fs::write(repo.path().join("build/make.sh"), "echo building more\n").unwrap();
    repo.commit("build changes");
    assert_ne!(before, hash(), "a change to build left test's hash");
}

/// A job needed through another (`test` needs `mid`, which needs `build`) counts too.
#[test]
fn an_archive_from_a_job_needed_through_another_is_trusted() {
    let steps = steps(ASSETS, ROOT, "", "tar xzf artifacts.tar.gz");
    assert_eq!(always_runs_warning(&repo_needing("[mid]", &steps)), None);
}
