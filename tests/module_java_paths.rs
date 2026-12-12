//! The `java` module with `path` set to a subdirectory, end to end on GitHub Actions in mockci:
//! the parent pom above `path`, a `.mvn` folder above it (Maven reads the nearest one up from the
//! build directory) and a settings file `.mvn/maven.config` names are all inputs.

mod support;

use support::fixture_repo::FixtureRepo;
use support::java::*;
use support::skip::{WORKFLOW, push, tests_ran};

/// A service whose pom inherits from the root pom through the default `../pom.xml`.
const PARENT_POM: &str = "<project>\n  <groupId>com.example</groupId>\n  <artifactId>parent</artifactId>\n  <version>1</version>\n  <packaging>pom</packaging>\n  <dependencyManagement>junit 4.13.2</dependencyManagement>\n</project>\n";
const SERVICE_POM: &str = "<project>\n  <parent>\n    <groupId>com.example</groupId>\n    <artifactId>parent</artifactId>\n    <version>1</version>\n  </parent>\n  <artifactId>service</artifactId>\n</project>\n";

fn service() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\nmodules:\n  - java: { path: service, cache: false }\ninputs: [\"service/src/**\"]\nsteps:\n  - run:\n      name: Run tests\n      command: echo tested\n",
        )
        .write(".java-version", "21\n")
        .write("pom.xml", PARENT_POM)
        .write(
            ".mvn/maven.config",
            "-s ${maven.multiModuleProjectDirectory}/ci/settings.xml\n",
        )
        .write("ci/settings.xml", "<settings/>\n")
        .write("service/pom.xml", SERVICE_POM)
        .write("service/src/Main.txt", "main\n")
        .generate();
    repo
}

#[test]
fn a_parent_pom_or_maven_setting_above_path_reruns_the_job() {
    for (path, contents) in [
        ("pom.xml", PARENT_POM.replace("4.13.2", "4.13.1")),
        (
            ".mvn/maven.config",
            "-s ${maven.multiModuleProjectDirectory}/ci/settings.xml\n--batch-mode\n".to_string(),
        ),
        (".mvn/jvm.config", "-Xmx2g\n".to_string()),
        (
            "ci/settings.xml",
            "<settings><offline>true</offline></settings>\n".to_string(),
        ),
    ] {
        let repo = service();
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
