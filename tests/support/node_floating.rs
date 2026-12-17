//! A `node` module fixture and a Node release index for the loose-version tests in mockci.

use super::fixture_repo::FixtureRepo;
use super::skip::simulator;
use cigen_mockci::Simulator;
use std::path::Path;

pub fn fixture(provider: &str, image: &str) -> FixtureRepo {
    let repo = files(provider, image);
    repo.generate();
    repo
}

/// The project `fixture` generates: Node 22 from `.nvmrc`, not generated.
pub fn files(provider: &str, image: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: {provider}\n"))
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: {image}\nmodules:\n  - node: {{ install: false, cache: false, package_manager: npm }}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo tested\n"
            ),
        )
        .write(".nvmrc", "22\n")
        .write("package.json", "{ \"name\": \"demo\" }\n")
        .write("src/index.js", "export const one = 1;\n");
    repo
}

/// Writes an `index.json` listing `versions`, newest first, all LTS releases of 22.
pub fn publish(dist: &Path, versions: &[&str]) {
    let entries: Vec<serde_json::Value> = versions
        .iter()
        .map(
            |version| serde_json::json!({ "version": version, "date": "2024-10-29", "lts": "Jod" }),
        )
        .collect();
    std::fs::write(
        dist.join("index.json"),
        serde_json::to_string(&entries).unwrap(),
    )
    .unwrap();
}

pub fn index_at(sim: &mut Simulator, dist: &Path) {
    sim.runner_env("CIGEN_NODE_DIST_URL", &format!("file://{}", dist.display()));
}

pub fn github_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("actions/setup-node", []);
    sim
}
