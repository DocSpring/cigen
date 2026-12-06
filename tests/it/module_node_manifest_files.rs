//! Files a manifest points the `node` module's install at, end to end in mockci: patches
//! (pnpm's `patchedDependencies`, Yarn's `patch:`), local packages (`file:`, `link:`,
//! `portal:`) and Yarn's `exec:` scripts. None is in the job's `inputs`; changing one reruns the
//! job.

use crate::support;

use cigen_mockci::Simulator;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A pnpm project in `web/` whose `package.json` has `fields` beside its package manager.
fn fixture(fields: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - node: { path: web }\ninputs: \"web/src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cd web && pnpm test\n",
        )
        .write(".nvmrc", "22\n")
        .write(
            "web/package.json",
            &format!("{{\"packageManager\": \"pnpm@9.15.0\"{fields}}}\n"),
        )
        .write("web/pnpm-lock.yaml", "lockfileVersion: '9.0'\n")
        .write("web/src/index.js", "export const one = 1;\n");
    repo
}

fn node_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("pnpm/action-setup", [])
        .stub_action("actions/setup-node", [])
        .provide_command("pnpm", "echo \"pnpm $*\"\n")
        .unwrap();
    sim
}

/// The job passes and skips; then changing `path` (which `files` wrote first) reruns it.
fn reruns_when_changed(fields: &str, files: &[(&str, &str)], path: &str) {
    let repo = fixture(fields);
    for (file, contents) in files {
        repo.write(file, contents);
    }
    repo.generate();
    let mut sim = node_simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    let changed = if path.ends_with(".json") {
        "{\"name\": \"changed\"}\n"
    } else {
        "changed\n"
    };
    repo.write(path, changed);
    let changed = repo.commit(&format!("change {path}"));
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(
        tests_ran(&run),
        "{fields}: changing {path} must rerun the job\n{run}"
    );
}

#[test]
fn a_pnpm_patch_outside_patches_reruns_the_job() {
    reruns_when_changed(
        r#", "pnpm": {"patchedDependencies": {"left-pad@1.3.0": "fixes/left-pad.patch"}}"#,
        &[("web/fixes/left-pad.patch", "--- a\n+++ b\n")],
        "web/fixes/left-pad.patch",
    );
    // pnpm 10 keeps it in the workspace file, relative to that file's folder.
    reruns_when_changed(
        "",
        &[
            (
                "pnpm-workspace.yaml",
                "packages: ['web']\npatchedDependencies:\n  left-pad@1.3.0: fixes/left-pad.patch\n",
            ),
            ("fixes/left-pad.patch", "--- a\n+++ b\n"),
        ],
        "fixes/left-pad.patch",
    );
}

#[test]
fn a_yarn_patch_reruns_the_job() {
    reruns_when_changed(
        r#", "resolutions": {"left-pad": "patch:left-pad@npm%3A1.3.0#./fixes/left-pad.patch"}"#,
        &[("web/fixes/left-pad.patch", "--- a\n+++ b\n")],
        "web/fixes/left-pad.patch",
    );
    // `~/` is the Yarn project's root.
    reruns_when_changed(
        r#", "dependencies": {"left-pad": "patch:left-pad@npm%3A1.3.0#~/fixes/left-pad.patch"}"#,
        &[("fixes/left-pad.patch", "--- a\n+++ b\n")],
        "fixes/left-pad.patch",
    );
}

#[test]
fn a_local_tarball_or_copied_directory_reruns_the_job() {
    reruns_when_changed(
        r#", "dependencies": {"vendored": "file:../vendor/vendored-1.0.0.tgz"}"#,
        &[("vendor/vendored-1.0.0.tgz", "tarball\n")],
        "vendor/vendored-1.0.0.tgz",
    );
    // A `file:` directory is copied in, so every file in it counts.
    reruns_when_changed(
        r#", "dependencies": {"lib": "file:../lib"}"#,
        &[
            ("lib/package.json", "{\"name\": \"lib\"}\n"),
            ("lib/index.js", "module.exports = 1;\n"),
        ],
        "lib/index.js",
    );
    // npm reads a bare path as `file:`.
    reruns_when_changed(
        r#", "dependencies": {"lib": "../lib"}"#,
        &[("lib/index.js", "module.exports = 1;\n")],
        "lib/index.js",
    );
    // Any spec starting with `.` is a path to npm, not only `./` and `../`.
    reruns_when_changed(
        r#", "dependencies": {"pkg": ".lib/pkg"}"#,
        &[("web/.lib/pkg/index.js", "module.exports = 1;\n")],
        "web/.lib/pkg/index.js",
    );
    // `.` is the manifest's own folder: every file in it counts.
    reruns_when_changed(
        r#", "dependencies": {"self": "."}"#,
        &[("web/README.md", "readme\n")],
        "web/README.md",
    );
}

#[test]
fn a_linked_package_reruns_the_job_through_its_manifest() {
    for protocol in ["link", "portal"] {
        reruns_when_changed(
            &format!(r#", "dependencies": {{"shared": "{protocol}:../shared"}}"#),
            &[("shared/package.json", "{\"name\": \"shared\"}\n")],
            "shared/package.json",
        );
    }
    // What a linked package points at is followed.
    reruns_when_changed(
        r#", "dependencies": {"shared": "link:../shared"}"#,
        &[
            (
                "shared/package.json",
                "{\"dependencies\": {\"deep\": \"file:./vendor/deep.tgz\"}}\n",
            ),
            ("shared/vendor/deep.tgz", "tarball\n"),
        ],
        "shared/vendor/deep.tgz",
    );
}

#[test]
fn a_yarn_exec_script_reruns_the_job() {
    reruns_when_changed(
        r#", "dependencies": {"generated": "exec:../tools/build-package.js"}"#,
        &[("tools/build-package.js", "// builds the package\n")],
        "tools/build-package.js",
    );
}

/// A linked package's source is the job's `inputs`, as a workspace package's is.
#[test]
fn a_linked_packages_source_is_left_to_inputs() {
    let repo = fixture(r#", "dependencies": {"shared": "link:../shared"}"#);
    repo.write("shared/package.json", "{\"name\": \"shared\"}\n")
        .write("shared/index.js", "module.exports = 1;\n")
        .generate();
    let mut sim = node_simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    repo.write("shared/index.js", "module.exports = 2;\n");
    let changed = repo.commit("change linked source");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
}

#[test]
fn a_workspace_members_references_rerun_the_job() {
    reruns_when_changed(
        "",
        &[
            ("web/pnpm-workspace.yaml", "packages: ['packages/*']\n"),
            (
                "web/packages/ui/package.json",
                "{\"dependencies\": {\"v\": \"file:../../../vendor/v.tgz\"}}\n",
            ),
            ("vendor/v.tgz", "tarball\n"),
        ],
        "vendor/v.tgz",
    );
}

/// Yarn percent-encodes a patch's source: a bound `file:` source's tarball is followed.
#[test]
fn a_patched_tarball_reruns_the_job() {
    reruns_when_changed(
        r#", "resolutions": {"x": "patch:x@file%3A../vendor/x.tgz%3A%3Alocator=app%2540workspace%253A.#./fixes/x.patch"}"#,
        &[
            ("vendor/x.tgz", "tarball\n"),
            ("web/fixes/x.patch", "--- a\n+++ b\n"),
        ],
        "vendor/x.tgz",
    );
}

/// A file the install reads that git doesn't track can't be hashed, so the job runs every time.
#[test]
fn an_untracked_referenced_file_runs_the_job_every_time() {
    let repo = fixture(r#", "dependencies": {"x": "file:../vendor/x.tgz"}"#);
    repo.write(".gitignore", "vendor/\n")
        .write("vendor/x.tgz", "tarball\n")
        .generate();
    let mut sim = node_simulator(&repo);
    let sha = repo.commit("initial");
    for attempt in 0..3 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(tests_ran(&run), "run {attempt} must run\n{run}");
    }
}

#[test]
fn a_planned_job_with_an_untracked_reference_runs_without_a_bug_warning() {
    let repo = fixture(r#", "dependencies": {"x": "file:../vendor/x.tgz"}"#);
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n",
    )
    .write(".gitignore", "vendor/\n")
    .write("vendor/x.tgz", "tarball\n")
    .generate();
    let mut sim = node_simulator(&repo);
    let sha = repo.commit("initial");
    for attempt in 0..2 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        let job = run.job("test");
        assert!(job.ran("Run tests"), "run {attempt} must run\n{run}");
        // The plan's hash and the job's are each used once, so they differ, and that's
        // expected rather than a cigen bug.
        let log = &job.step("Compute source hash").log;
        assert!(!log.contains("cigen bug"), "run {attempt}\n{run}");
    }
}
