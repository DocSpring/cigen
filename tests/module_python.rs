//! The `python` module end to end on GitHub Actions, in mockci (#310): a job installs its
//! dependencies only when it runs, a change to a file the module contributes reruns it, and a
//! new Python or uv release that its version takes in reruns it too.

mod support;

use support::python::*;
use support::skip::{WORKFLOW, push, tests_ran};

#[test]
fn github_installs_only_when_the_job_runs() {
    let repo = fixture(": { cache: false }");
    let mut sim = github_simulator(&repo);
    let _indexes = indexes(&mut sim);
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first), "{first}");
    let log = &first.job("test").step(INSTALL).log;
    assert!(log.contains("uv sync --locked"), "{first}");

    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!tests_ran(&second), "{second}");
    assert!(
        !second.job("test").ran(INSTALL),
        "a skipped job installs nothing\n{second}"
    );
}

#[test]
fn changing_a_file_the_module_contributes_reruns_the_job() {
    // None of these is in the job's `inputs`; the python module adds them.
    for (path, contents) in [
        (
            "pyproject.toml",
            "[project]\nname = \"demo\"\nversion = \"0.2.0\"\nrequires-python = \">=3.12\"\n",
        ),
        (
            "uv.lock",
            "version = 1\nrequires-python = \">=3.12\"\n# changed\n",
        ),
        ("uv.toml", "native-tls = true\n"),
        (".python-version", "3.13\n"),
        ("setup.cfg", "[metadata]\nname = demo\n"),
        ("setup.py", "from setuptools import setup\nsetup()\n"),
    ] {
        let repo = fixture(": { cache: false }");
        let mut sim = github_simulator(&repo);
        let _indexes = indexes(&mut sim);
        let first = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

        repo.write(path, contents);
        let changed = repo.commit(&format!("change {path}"));
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(tests_ran(&run), "changing {path} must rerun the job\n{run}");
    }
}

#[test]
fn pip_installs_from_requirements_and_reruns_when_they_change() {
    let repo = pip_files(": { cache: false }");
    repo.generate();
    let mut sim = github_simulator(&repo);
    let _indexes = indexes(&mut sim);
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    // Exactly the hashed set (#462's review): `--no-deps`, so pip adds no dependency the files
    // don't pin, and `pip check`, which fails the job when they aren't the complete set.
    let log = &run.job("test").step(INSTALL).log;
    assert!(
        log.contains("pip install --no-deps -r requirements.txt"),
        "{run}"
    );
    assert!(log.contains("python -m pip check"), "{run}");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    for (path, contents) in [
        ("requirements.txt", "pytest==8.3.5\n"),
        ("requirements-dev.txt", "ruff==0.8.1\n"),
    ] {
        repo.write(path, contents);
        let changed = repo.commit(&format!("change {path}"));
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(tests_ran(&run), "changing {path} must rerun the job\n{run}");
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
    }
}

#[test]
fn a_new_python_release_the_version_takes_in_reruns_the_job() {
    let repo = fixture(": { cache: false }");
    let mut sim = github_simulator(&repo);
    let (python, _uv) = indexes(&mut sim);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    // Python 3.12.9 ships; `.python-version` says 3.12, and nothing in the repository changes.
    publish_python(python.path(), &["3.13.1", "3.12.9", "3.12.8"]);
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        tests_ran(&run),
        "a new Python 3.12 must rerun the job\n{run}"
    );
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    // 3.13.2 doesn't match 3.12.
    publish_python(python.path(), &["3.13.2", "3.12.9", "3.12.8"]);
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

#[test]
fn a_new_uv_release_the_version_takes_in_reruns_the_job() {
    let repo = fixture(": { cache: false, uv_version: \"0.13.x\" }");
    let mut sim = github_simulator(&repo);
    let (_python, uv) = indexes(&mut sim);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    publish_uv(uv.path(), &["0.13.14", "0.13.13"]);
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&run), "a new uv 0.13 must rerun the job\n{run}");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    publish_uv(uv.path(), &["0.14.0", "0.13.14", "0.13.13"]);
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

/// A uv flag is part of the install, so turning one on reruns the job (#784).
#[test]
fn turning_on_a_uv_flag_reruns_the_job() {
    let repo = fixture(": { cache: false }");
    let mut sim = github_simulator(&repo);
    let _indexes = indexes(&mut sim);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job(": { cache: false, all_packages: true }"),
    )
    .generate();
    let changed = repo.commit("install every workspace member");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(tests_ran(&run), "{run}");
    assert!(
        run.job("test")
            .step(INSTALL)
            .log
            .contains("uv sync --locked --all-packages"),
        "{run}"
    );
}

/// `install: false` in a project with no lockfile (#869): the job installs only Python, skips
/// when nothing changed, and reruns when a new Python release that its version takes in ships.
#[test]
fn install_false_installs_python_alone_and_reruns_on_a_new_release() {
    let repo = bare_fixture(": { install: false }");
    let mut sim = github_simulator(&repo);
    let (python, _uv) = indexes(&mut sim);
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first), "{first}");
    assert!(
        first
            .job("test")
            .steps
            .iter()
            .all(|step| step.name != INSTALL),
        "nothing to install\n{first}"
    );
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    publish_python(python.path(), &["3.13.1", "3.12.9", "3.12.8"]);
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        tests_ran(&run),
        "a new Python 3.12 must rerun the job\n{run}"
    );
}
