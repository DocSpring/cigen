//! The `python` module's fixtures: a Python project tested with `modules: [python]`, fakes for
//! `python`, `uv` and `pip` (mockci runs steps on the host), and release indexes for Python
//! (setup-python's versions manifest) and uv (Astral's `uv.ndjson`) in a local directory.

use super::fixture_repo::FixtureRepo;
use super::skip::simulator;
use cigen_mockci::Simulator;
use std::path::Path;

pub const INSTALL: &str = "Install Python dependencies";

/// The job: the `python` module with `params` (YAML after `python`, such as `: { cache: false }`).
pub fn job(params: &str) -> String {
    format!(
        "image: ubuntu-latest\nmodules:\n  - python{params}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: uv run pytest\n"
    )
}

/// A uv project: `pyproject.toml`, `uv.lock` and `.python-version` (`3.12`), not generated.
pub fn files(params: &str) -> FixtureRepo {
    let repo = project(params);
    repo.write("uv.lock", "version = 1\nrequires-python = \">=3.12\"\n");
    repo
}

/// A pip project: `pyproject.toml`, `requirements.txt`, `requirements-dev.txt` and
/// `.python-version`, not generated.
pub fn pip_files(params: &str) -> FixtureRepo {
    let repo = project(params);
    repo.write("requirements.txt", "pytest==8.3.4\n")
        .write("requirements-dev.txt", "ruff==0.8.0\n");
    repo
}

/// A project with neither a lockfile nor a requirements file: `pyproject.toml` and
/// `.python-version`, generated.
pub fn bare_fixture(params: &str) -> FixtureRepo {
    let repo = project(params);
    repo.generate();
    repo
}

/// The config, `pyproject.toml`, `.python-version` and a source file.
fn project(params: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", &job(params))
        .write(
            "pyproject.toml",
            "[project]\nname = \"demo\"\nversion = \"0.1.0\"\nrequires-python = \">=3.12\"\n",
        )
        .write(".python-version", "3.12\n")
        .write("src/demo/__init__.py", "ONE = 1\n");
    repo
}

pub fn fixture(params: &str) -> FixtureRepo {
    let repo = files(params);
    repo.generate();
    repo
}

/// Writes setup-python's `versions-manifest.json` listing `versions`, newest first, each stable
/// with a Linux x64 build.
pub fn publish_python(dir: &Path, versions: &[&str]) {
    let entries: Vec<serde_json::Value> = versions
        .iter()
        .map(|version| {
            serde_json::json!({
                "version": version,
                "stable": !version.contains(['a', 'b', 'r']),
                "release_url": "",
                "files": [{
                    "filename": format!("python-{version}-linux-24.04-x64.tar.gz"),
                    "arch": "x64",
                    "platform": "linux",
                    "platform_version": "24.04",
                    "download_url": "",
                }],
            })
        })
        .collect();
    std::fs::write(
        dir.join("versions-manifest.json"),
        serde_json::to_string(&entries).unwrap(),
    )
    .unwrap();
}

/// Writes Astral's `uv.ndjson` listing `versions`, newest first.
pub fn publish_uv(dir: &Path, versions: &[&str]) {
    let lines: Vec<String> = versions
        .iter()
        .map(|version| {
            serde_json::json!({ "version": version, "date": "2026-12-01T00:00:00Z", "artifacts": [] })
                .to_string()
        })
        .collect();
    std::fs::write(dir.join("uv.ndjson"), lines.join("\n") + "\n").unwrap();
}

/// The variables that point cigen at the indexes in `python` and `uv`.
pub fn index_env(python: &Path, uv: &Path) -> [(&'static str, String); 2] {
    [
        (
            "CIGEN_PYTHON_VERSIONS_URL",
            format!("file://{}", python.display()),
        ),
        ("CIGEN_UV_VERSIONS_URL", format!("file://{}", uv.display())),
    ]
}

/// Release indexes for a simulator: Python 3.12.8 and uv 0.13.13, in two directories kept
/// alive by the returned guards.
pub fn indexes(sim: &mut Simulator) -> (tempfile::TempDir, tempfile::TempDir) {
    let python = tempfile::tempdir().unwrap();
    let uv = tempfile::tempdir().unwrap();
    publish_python(python.path(), &["3.13.1", "3.12.8"]);
    publish_uv(uv.path(), &["0.13.13"]);
    for (name, value) in index_env(python.path(), uv.path()) {
        sim.runner_env(name, &value);
    }
    (python, uv)
}

/// mockci runs steps on the host, so `python`, `uv` and `pip` are fakes that say what they were
/// asked to do.
pub fn fakes(sim: &mut Simulator) {
    sim.provide_command("python", "echo \"python $*\"\n")
        .unwrap()
        .provide_command("uv", "echo \"uv $*\"\n")
        .unwrap()
        .provide_command("pip", "echo \"pip $*\"\n")
        .unwrap();
}

pub fn github_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("actions/setup-python", []);
    sim.stub_action("astral-sh/setup-uv", []);
    fakes(&mut sim);
    sim
}

/// Writes PyPy's `versions.json` listing `releases` as (PyPy version, Python version), each
/// stable.
pub fn publish_pypy(dir: &Path, releases: &[(&str, &str)]) {
    let entries: Vec<serde_json::Value> = releases
        .iter()
        .map(|(pypy, python)| {
            serde_json::json!({ "pypy_version": pypy, "python_version": python, "stable": true, "files": [] })
        })
        .collect();
    std::fs::write(
        dir.join("versions.json"),
        serde_json::to_string(&entries).unwrap(),
    )
    .unwrap();
}
