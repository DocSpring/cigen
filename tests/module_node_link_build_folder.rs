//! A workspace package that depends on another package's build output by path (#1089):
//! `"@x/api": "../../packages/api/dist"`, which pnpm installs as `link:` to a folder git ignores
//! and a step builds later. The `node` module hashes the tracked files of the workspace package
//! that holds the folder, so the job skips, and a change to that package's sources reruns it. A
//! folder in no listed package still makes the job run every time.

mod support;

use cigen_mockci::Simulator;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A pnpm workspace whose app depends on `spec`, with `workspace` as `pnpm-workspace.yaml`.
fn fixture(spec: &str, workspace: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "modules: [node]\ninputs: \"examples/app/src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cd examples/app && pnpm test\n",
        )
        .write(".nvmrc", "22\n")
        .write(".gitignore", "dist/\n")
        .write("package.json", "{\"packageManager\": \"pnpm@9.15.0\"}\n")
        .write("pnpm-lock.yaml", "lockfileVersion: '9.0'\n")
        .write("pnpm-workspace.yaml", workspace)
        .write(
            "packages/api/package.json",
            "{\"name\": \"@x/api\", \"scripts\": {\"build\": \"rollup -c\"}}\n",
        )
        .write("packages/api/src/index.ts", "export const one = 1;\n")
        .write(
            "examples/app/package.json",
            &format!("{{\"name\": \"app\", \"dependencies\": {{\"@x/api\": \"{spec}\"}}}}\n"),
        )
        .write("examples/app/src/main.js", "import '@x/api';\n");
    repo
}

const LISTED: &str = "packages:\n  - packages/api\n  - examples/app\n";

fn node_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("pnpm/action-setup", [])
        .stub_action("actions/setup-node", [])
        .provide_command("pnpm", "echo \"pnpm $*\"\n")
        .unwrap();
    sim
}

/// The job runs, skips on the same commit, then reruns after `path` changes.
fn skips_then_reruns(spec: &str, path: &str) {
    let repo = fixture(spec, LISTED);
    repo.generate();
    let mut sim = node_simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    let again = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(!tests_ran(&again), "{spec}: the job must skip\n{again}");

    repo.write(path, "export const one = 2;\n");
    let changed = repo.commit(&format!("change {path}"));
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(
        tests_ran(&run),
        "{spec}: changing {path} must rerun the job\n{run}"
    );
}

#[test]
fn a_bare_path_into_a_packages_build_folder_reruns_on_its_sources() {
    skips_then_reruns("../../packages/api/dist", "packages/api/src/index.ts");
}

#[test]
fn a_link_into_a_packages_build_folder_reruns_on_its_sources() {
    skips_then_reruns("link:../../packages/api/dist", "packages/api/src/index.ts");
}

#[test]
fn a_build_folder_in_no_listed_package_never_skips() {
    // `packages/api` isn't a workspace member here, so its files say nothing about the folder.
    let repo = fixture(
        "link:../../packages/api/dist",
        "packages:\n  - examples/app\n",
    );
    repo.generate();
    let mut sim = node_simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    let again = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(tests_ran(&again), "the job must run every time\n{again}");
}
