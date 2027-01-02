//! The `deno` module's fixtures: a Deno project tested with `modules: [deno]`, setup-deno
//! stubbed and a fake `deno` (mockci runs steps on the host), and Deno's release list in a
//! local file.

use super::fixture_repo::FixtureRepo;
use super::skip::simulator;
use cigen_mockci::Simulator;
use std::path::Path;

pub const TESTS: &str = "Run tests";

/// The job: the `deno` module with `params` (YAML after `deno`, such as `: { version: 2.x }`).
/// The cache is off: mockci caches only paths in the workspace or under `~/`, and `DENO_DIR` is
/// under `$RUNNER_TEMP` (`src/modules/deno/tests.rs` checks its steps).
pub fn job(params: &str) -> String {
    let params = if params.is_empty() {
        ": { cache: false }".to_string()
    } else {
        params.to_string()
    };
    format!(
        "image: ubuntu-latest\nmodules:\n  - deno{params}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: {TESTS}\n      command: deno test\n"
    )
}

/// A Deno project pinned by `.dvmrc` (`pin`), with a `deno.json`, a lockfile and a source file,
/// generated with the module's `params`.
pub fn fixture(pin: &str, params: &str) -> FixtureRepo {
    fixture_with(&[(".dvmrc", pin)], params)
}

/// The same project with `files` (a pin of its own) in place of the `.dvmrc`. An empty text
/// writes nothing.
pub fn fixture_with(files: &[(&str, &str)], params: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", &job(params))
        .write("deno.json", "{\"tasks\": {}}\n")
        .write("deno.lock", "{\"version\": \"4\"}\n")
        .write("src/main.ts", "console.log(1);\n");
    for (path, text) in files {
        if !text.is_empty() {
            repo.write(path, text);
        }
    }
    repo.generate();
    repo
}

/// Writes Deno's release list (`versions.json`) to `dir`, listing `versions` (`v2.1.4`), newest
/// first, as the real list does.
pub fn publish_deno(dir: &Path, versions: &[&str]) {
    let list = serde_json::json!({ "cli": versions });
    std::fs::write(dir.join("versions.json"), list.to_string()).unwrap();
}

/// A release list for a simulator, listing Deno 2.2.0, a 2.3 prerelease and 2.1.4, in a
/// directory held by the returned guard.
pub fn releases(sim: &mut Simulator) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    publish_deno(dir.path(), &["v2.3.0-rc.1", "v2.2.0", "v2.1.4", "v1.46.3"]);
    sim.runner_env(
        "CIGEN_DENO_RELEASES_URL",
        &format!("file://{}", dir.path().join("versions.json").display()),
    );
    dir
}

/// A simulator with setup-deno stubbed and a fake `deno` that says what it was asked to do.
pub fn github_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("denoland/setup-deno", [("deno-version", "2.2.0")]);
    sim.provide_command("deno", "echo \"deno $*\"\n").unwrap();
    sim
}
