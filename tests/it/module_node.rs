//! The `node` module end to end: a job that uses it skips with nothing installed, and reruns
//! in mockci when a file the module contributes or its parameters change.

use crate::support;

use cigen_mockci::{RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const INSTALL_STEP: &str = "Install dependencies";

/// A pnpm project in `web/`, with Node pinned at the root.
fn node_fixture(params: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "modules:\n  - node: {{ path: web{params} }}\ninputs: \"web/src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cd web && pnpm test\n"
            ),
        )
        .write(".nvmrc", "22\n")
        .write(
            "web/package.json",
            "{\"packageManager\": \"pnpm@9.15.0\", \"scripts\": {\"test\": \"echo ok\"}}\n",
        )
        .write("web/pnpm-lock.yaml", "lockfileVersion: '9.0'\n")
        .write("web/src/index.js", "export const one = 1;\n")
        .generate();
    repo
}

/// mockci runs steps on the host, so the actions are stubs and `pnpm` is a fake.
fn node_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("pnpm/action-setup", [])
        .stub_action("actions/setup-node", [])
        .provide_command("pnpm", "echo \"pnpm $*\"\n")
        .unwrap();
    sim
}

fn installed(run: &RunReport) -> bool {
    run.job("test").ran(INSTALL_STEP)
}

#[test]
fn the_module_installs_only_when_the_job_runs() {
    let repo = node_fixture("");
    let mut sim = node_simulator(&repo);
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first));
    let log = &first.job("test").step(INSTALL_STEP).log;
    assert!(log.contains("pnpm install --frozen-lockfile"), "{first}");

    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!tests_ran(&second));
    assert!(
        !installed(&second),
        "a skipped job installs nothing\n{second}"
    );
}

#[test]
fn changing_a_file_the_module_contributes_reruns_the_job() {
    // None of these is in the job's `inputs`; the node module adds them.
    for (path, contents) in [
        ("web/pnpm-lock.yaml", "lockfileVersion: '9.0'\n# changed\n"),
        ("web/.npmrc", "auto-install-peers=true\n"),
        ("web/pnpm-workspace.yaml", "packages: ['packages/*']\n"),
        ("web/packages/ui/package.json", "{\"name\": \"ui\"}\n"),
        (".nvmrc", "22.11.0\n"),
        // A version file beside the package wins over the root's.
        ("web/.node-version", "22.12.0\n"),
        ("web/patches/left-pad.patch", "--- a\n+++ b\n"),
        // pnpm checksums its pnpmfile into the lockfile; Yarn Berry loads plugins to install.
        ("web/.pnpmfile.cjs", "module.exports = { hooks: {} };\n"),
        ("web/.pnpmfile.mjs", "export const hooks = {};\n"),
        ("web/.yarn/plugins/plugin.cjs", "module.exports = {};\n"),
        ("web/.yarn/cache/left-pad.zip", "zip\n"),
        // The package manager walks up from `path` for its config and workspace files.
        (".npmrc", "auto-install-peers=true\n"),
        (".yarnrc", "registry \"https://registry.example.com\"\n"),
        (".yarnrc.yml", "nodeLinker: node-modules\n"),
        ("pnpm-workspace.yaml", "packages: ['web']\n"),
        (".pnpmfile.cjs", "module.exports = { hooks: {} };\n"),
        (".yarn/releases/yarn-4.5.0.cjs", "// yarn\n"),
        (".yarn/plugins/plugin.cjs", "module.exports = {};\n"),
        ("patches/left-pad.patch", "--- a\n+++ b\n"),
    ] {
        let repo = node_fixture("");
        let mut sim = node_simulator(&repo);
        let first = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

        repo.write(path, contents);
        let changed = repo.commit(&format!("change {path}"));
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(tests_ran(&run), "changing {path} must rerun the job\n{run}");
        assert!(installed(&run), "{run}");
    }
}

#[test]
fn a_pnpmfile_named_in_the_workspace_file_or_npmrc_reruns_the_job() {
    for (config, contents) in [
        ("web/pnpm-workspace.yaml", "pnpmfile: hooks/pnpmfile.cjs\n"),
        ("web/.npmrc", "pnpmfile=hooks/pnpmfile.cjs\n"),
        // At the root, the path is relative to the root.
        (
            "pnpm-workspace.yaml",
            "packages: ['web']\npnpmfile: web/hooks/pnpmfile.cjs\n",
        ),
    ] {
        let repo = node_fixture("");
        repo.write(config, contents)
            .write("web/hooks/pnpmfile.cjs", "module.exports = {};\n");
        let mut sim = node_simulator(&repo);
        let first = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

        repo.write(
            "web/hooks/pnpmfile.cjs",
            "module.exports = { hooks: {} };\n",
        );
        let changed = repo.commit("change the pnpmfile");
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(
            tests_ran(&run),
            "{config}: changing the pnpmfile must rerun the job\n{run}"
        );
    }
}

#[test]
fn yarn_files_at_paths_yarnrc_names_rerun_the_job() {
    // Paths in a `.yarnrc.yml` are relative to its folder.
    for (config, contents, file) in [
        (
            "web/.yarnrc.yml",
            "yarnPath: tools/yarn.cjs\n",
            "web/tools/yarn.cjs",
        ),
        (
            "web/.yarnrc.yml",
            "plugins:\n  - path: tools/plugin.cjs\n    spec: plugin\n",
            "web/tools/plugin.cjs",
        ),
        (
            "web/.yarnrc.yml",
            "plugins:\n  - tools/plugin.cjs\n",
            "web/tools/plugin.cjs",
        ),
        (
            "web/.yarnrc.yml",
            "cacheFolder: tools/cache\n",
            "web/tools/cache/left-pad.zip",
        ),
        (
            "web/.yarnrc.yml",
            "patchFolder: tools/patches\n",
            "web/tools/patches/left-pad.patch",
        ),
        (
            ".yarnrc.yml",
            "yarnPath: web/tools/yarn.cjs\n",
            "web/tools/yarn.cjs",
        ),
        // A nested package's own `.yarnrc.yml`, which Yarn reads when a step runs it there.
        (
            "web/packages/a/.yarnrc.yml",
            "yarnPath: tools/yarn.cjs\n",
            "web/packages/a/tools/yarn.cjs",
        ),
        (
            "web/packages/a/.yarnrc.yml",
            "plugins:\n  - ../../plugins/a.cjs\n",
            "web/plugins/a.cjs",
        ),
    ] {
        let repo = node_fixture("");
        repo.write(config, contents).write(file, "one\n");
        let mut sim = node_simulator(&repo);
        let first = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

        repo.write(file, "two\n");
        let changed = repo.commit(&format!("change {file}"));
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(
            tests_ran(&run),
            "{config} {contents}: changing {file} must rerun the job\n{run}"
        );
    }
}

#[test]
fn at_the_root_a_nested_yarnrc_names_paths_from_its_own_folder() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - node\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: pnpm test\n",
        )
        .write(".nvmrc", "22\n")
        .write(
            "package.json",
            "{\"packageManager\": \"pnpm@9.15.0\", \"scripts\": {\"test\": \"echo ok\"}}\n",
        )
        .write("pnpm-lock.yaml", "lockfileVersion: '9.0'\n")
        .write("packages/a/.yarnrc.yml", "yarnPath: tools/yarn.cjs\n")
        .write("packages/a/tools/yarn.cjs", "one\n")
        .write("src/index.js", "export const one = 1;\n")
        .generate();
    let mut sim = node_simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write("packages/a/tools/yarn.cjs", "two\n");
    let changed = repo.commit("change the nested package's Yarn");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(
        tests_ran(&run),
        "changing packages/a/tools/yarn.cjs must rerun the job\n{run}"
    );
}

#[test]
fn changing_the_modules_parameters_reruns_the_job() {
    let repo = node_fixture("");
    let mut sim = node_simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        "modules:\n  - node: { path: web, cache: false }\ninputs: \"web/src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cd web && pnpm test\n",
    )
    .generate();
    let changed = repo.commit("no cache");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
}

#[test]
fn a_node_version_from_engines_reruns_the_job_when_it_changes() {
    let repo = FixtureRepo::new();
    let package = |range: &str| {
        format!(
            "{{\"packageManager\": \"pnpm@9.15.0\", \"engines\": {{\"node\": \"{range}\"}}, \"scripts\": {{\"test\": \"echo ok\"}}}}\n"
        )
    };
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - node\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: pnpm test\n",
        )
        .write("package.json", &package(">=20"))
        .write("pnpm-lock.yaml", "lockfileVersion: '9.0'\n")
        .write("src/index.js", "export const one = 1;\n")
        .generate();
    let mut sim = node_simulator(&repo);
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(tests_ran(&run), "{run}");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write("package.json", &package(">=22"));
    let changed = repo.commit("require Node 22");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(
        tests_ran(&run),
        "changing engines.node must rerun the job\n{run}"
    );
}
