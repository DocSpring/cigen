//! The `java` module end to end on GitHub Actions, in mockci: a restored Maven repository never
//! holds the project's own artifacts, a change to a file the module contributes reruns the job,
//! and a new Temurin release its version takes in reruns it too.

mod support;

use support::java::*;
use support::skip::{WORKFLOW, push, tests_ran};

#[test]
fn a_restored_repository_never_hands_the_build_an_old_sibling() {
    let repo = fixture("");
    let (mut sim, _releases) = github_simulator(&repo);
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(tests_ran(&run), "{run}");
    let log = &run.job("test").step(BUILD).log;
    assert!(
        log.contains("lib built from the workspace: hello from the first lib"),
        "{run}"
    );
    assert!(run.job("test").ran("Save Maven's repository"), "{run}");

    // `lib` changes; its pom, and so the cache's key, doesn't.
    repo.write("lib/src/Greeting.txt", "hello from the second lib\n");
    let second = repo.commit("change lib");
    let run = sim.run(WORKFLOW, &push(&second)).unwrap();
    assert!(tests_ran(&run), "{run}");
    let log = &run.job("test").step(BUILD).log;
    // The third-party download came back from the cache, the project's own lib didn't.
    assert!(log.contains("dep from the local repository"), "{run}");
    assert!(
        log.contains("app linked against: hello from the second lib"),
        "the build must see the commit's lib, not a SNAPSHOT from the cache\n{run}"
    );
    // Only the project's own artifacts go: a dependency in its groupId comes back.
    assert!(log.contains("util from the local repository"), "{run}");
    // A third-party SNAPSHOT and Maven's markers never come back from the cache.
    assert!(!log.contains("restored: "), "{run}");
    // dep's record of the repository it came from stays, so only that repository may serve it.
    assert!(
        log.contains("dep's origin record from the local repository"),
        "_remote.repositories must survive the clean-up\n{run}"
    );
}

#[test]
fn a_group_inherited_from_an_external_parent_leaves_its_other_artifacts_cached() {
    // The root pom takes com.example from a parent in a remote repository, as Jenkins plugins do.
    let repo = fixture("");
    repo.write(
        "pom.xml",
        &ROOT_POM.replace(
            "  <groupId>com.example</groupId>\n",
            "  <parent>\n    <groupId>com.example</groupId>\n    <artifactId>company-parent</artifactId>\n    <version>3</version>\n    <relativePath/>\n  </parent>\n",
        ),
    )
    .generate();
    let (mut sim, _releases) = github_simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write("lib/src/Greeting.txt", "hello from the second lib\n");
    let second = repo.commit("change lib");
    let run = sim.run(WORKFLOW, &push(&second)).unwrap();
    let log = &run.job("test").step(BUILD).log;
    assert!(log.contains("util from the local repository"), "{run}");
    assert!(
        log.contains("app linked against: hello from the second lib"),
        "{run}"
    );
}

#[test]
fn changing_a_file_the_module_contributes_reruns_the_job() {
    // None of these is in the job's `inputs`; the java module adds them.
    for (path, contents) in [
        ("pom.xml", ROOT_POM.replace("1.0-SNAPSHOT", "1.1-SNAPSHOT")),
        ("app/pom.xml", module_pom("application")),
        (".mvn/maven.config", "--batch-mode\n".to_string()),
        (
            ".mvn/wrapper/maven-wrapper.properties",
            "distributionUrl=x\n".to_string(),
        ),
        ("mvnw", "#!/bin/sh\nexec mvn \"$@\"\n".to_string()),
        (".java-version", "21.0\n".to_string()),
    ] {
        let repo = fixture(": { cache: false }");
        let (mut sim, _releases) = github_simulator(&repo);
        let first = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

        repo.write(path, &contents);
        let changed = repo.commit(&format!("change {path}"));
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(tests_ran(&run), "changing {path} must rerun the job\n{run}");
    }
}

#[test]
fn a_new_temurin_release_the_version_takes_in_reruns_the_job() {
    let repo = fixture(": { cache: false }");
    let (mut sim, releases) = github_simulator(&repo);
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&run), "{run}");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    // Temurin 21.0.14 ships; `.java-version` says 21, and nothing in the repository changes.
    publish_temurin(
        releases.path(),
        21,
        &["21.0.14+7.0.LTS", "21.0.13+9.0.LTS", "21.0.12+7.0.LTS"],
    );
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        tests_ran(&run),
        "a new Temurin 21 must rerun the job\n{run}"
    );
    let setup = &run.job("test").step("Set up Java").log;
    assert!(
        setup.contains("21.0.14+7.0.LTS"),
        "the job installs the new release\n{run}"
    );
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}
