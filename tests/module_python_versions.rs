//! Every input that picks the Python, uv or pip version moves the `python` module's job hash
//! (#310): `.python-version`, `requires-python`, `uv.lock`, `requirements*.txt`, and the
//! module's `version:`, `uv_version:` and `package_manager:`. Through `cigen hash`, with the
//! release indexes in local directories.

mod support;

use support::fixture_repo::FixtureRepo;
use support::python::*;

/// `cigen hash --job test` in `repo`, resolving against indexes listing Python 3.13.1 and
/// 3.12.8 and uv 0.13.13 and 0.12.9.
fn hash_in(repo: &FixtureRepo) -> String {
    let python = tempfile::tempdir().unwrap();
    let uv = tempfile::tempdir().unwrap();
    publish_python(python.path(), &["3.13.1", "3.12.8"]);
    publish_uv(uv.path(), &["0.13.13", "0.12.9"]);
    let mut command = support::cigen();
    command
        .current_dir(repo.path())
        .args(["hash", "--job", "test"]);
    for (name, value) in index_env(python.path(), uv.path()) {
        command.env(name, value);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Generates and commits `repo`, hashes, applies `change`, commits, and asserts the hash moved
/// and holds still when hashed again.
fn moves(label: &str, repo: &FixtureRepo, change: &dyn Fn(&FixtureRepo)) {
    repo.generate();
    repo.commit("initial");
    let before = hash_in(repo);
    assert_eq!(before, hash_in(repo), "{label}: the hash must be stable");
    change(repo);
    repo.generate();
    repo.commit(label);
    let after = hash_in(repo);
    assert_ne!(before, after, "{label} must move the hash");
    assert_eq!(after, hash_in(repo), "{label}: the new hash must be stable");
}

#[test]
fn the_python_version_file_moves_the_hash() {
    moves(".python-version", &files(""), &|repo| {
        repo.write(".python-version", "3.13\n");
    });
}

#[test]
fn requires_python_moves_the_hash() {
    // With no `.python-version`, `requires-python` picks the version.
    let repo = files("");
    std::fs::remove_file(repo.path().join(".python-version")).unwrap();
    moves("requires-python", &repo, &|repo| {
        repo.write(
            "pyproject.toml",
            "[project]\nname = \"demo\"\nversion = \"0.1.0\"\nrequires-python = \"==3.12.*\"\n",
        );
    });
}

#[test]
fn the_uv_lockfile_moves_the_hash() {
    moves("uv.lock", &files(""), &|repo| {
        repo.write("uv.lock", "version = 1\nrequires-python = \">=3.13\"\n");
    });
}

#[test]
fn a_requirements_file_moves_the_hash() {
    for path in ["requirements.txt", "requirements-dev.txt"] {
        moves(path, &pip_files(""), &|repo| {
            repo.write(path, "pytest==9.0.0\n");
        });
    }
}

#[test]
fn the_version_parameter_moves_the_hash() {
    moves("version:", &files(": { version: \"3.12\" }"), &|repo| {
        repo.write(
            ".cigen/workflows/ci/jobs/test.yml",
            &job(": { version: \"3.13\" }"),
        );
    });
}

#[test]
fn the_uv_version_parameter_moves_the_hash() {
    moves(
        "uv_version:",
        &files(": { uv_version: \"0.12.x\" }"),
        &|repo| {
            repo.write(
                ".cigen/workflows/ci/jobs/test.yml",
                &job(": { uv_version: \"0.13.x\" }"),
            );
        },
    );
}

#[test]
fn the_package_manager_parameter_moves_the_hash() {
    // Both lockfiles are there, so the parameter alone picks uv or pip.
    let repo = files(": { package_manager: uv }");
    repo.write("requirements.txt", "pytest==8.3.4\n");
    moves("package_manager:", &repo, &|repo| {
        repo.write(
            ".cigen/workflows/ci/jobs/test.yml",
            &job(": { package_manager: pip }"),
        );
    });
}

/// A file git ignores isn't in CI's checkout (`cigen::tree`), so it never picks the package
/// manager or Python's version: a local `uv.lock` beside `requirements.txt` leaves pip, and a
/// local `.python-version` leaves `requires-python`.
#[test]
fn an_ignored_file_never_picks_the_manager_or_the_version() {
    let repo = pip_files("");
    repo.write(".gitignore", "uv.lock\n.python-version\n")
        .write("uv.lock", "version = 1\nrequires-python = \">=3.12\"\n")
        .write(".python-version", "3.13\n")
        .generate();
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(workflow.contains("python -m pip install"), "{workflow}");
    assert!(!workflow.contains("uv sync"), "{workflow}");
    assert!(
        workflow.contains("python-version-file: ${{ fromJSON(steps.cigen.outputs.hash-outputs).")
            && workflow.contains("'pyproject.toml'"),
        "{workflow}"
    );
}

/// uv finds its settings in `path` or the nearest folder above it, as cigen must, or it would
/// install a uv that `uv sync` refuses (#462's review): a root `uv.toml` pins uv for `path: app`.
#[test]
fn uvs_required_version_in_a_folder_above_path_picks_uv() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", &job(": { path: app }"))
        .write(
            "app/pyproject.toml",
            "[project]\nname = \"demo\"\nversion = \"0.1.0\"\nrequires-python = \">=3.12\"\n",
        )
        .write("app/uv.lock", "version = 1\nrequires-python = \">=3.12\"\n")
        .write("app/.python-version", "3.12\n")
        .write("uv.toml", "required-version = \"==0.12.9\"\n")
        .write("src/demo/__init__.py", "ONE = 1\n");
    repo.generate();
    repo.commit("initial");
    let python = tempfile::tempdir().unwrap();
    let uv = tempfile::tempdir().unwrap();
    publish_python(python.path(), &["3.13.1", "3.12.8"]);
    publish_uv(uv.path(), &["0.13.13", "0.12.9"]);
    let mut command = support::cigen();
    command.current_dir(repo.path()).args(["explain", "test"]);
    for (name, value) in index_env(python.path(), uv.path()) {
        command.env(name, value);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("0.12.9"), "{text}");
    // The resolved release, in parentheses: the version cigen itself reports may match.
    assert!(!text.contains("(0.13.13"), "{text}");
    // A `pyproject.toml` with no `[tool.uv]` between them doesn't stop the search.
    moves("the root uv.toml", &repo, &|repo| {
        repo.write("uv.toml", "required-version = \"==0.13.13\"\n");
    });
}
