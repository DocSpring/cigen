//! The `java` module's fixtures: a two-module Maven project (`lib`, and `app`, which depends on
//! it), a fake `mvn` (mockci runs steps on the host), and Temurin's release list in a local
//! directory, standing in for the Adoptium API.

use super::fixture_repo::FixtureRepo;
use super::skip::simulator;
use cigen_mockci::Simulator;
use std::path::Path;

pub const BUILD: &str = "Build the app";

/// The root pom: the project's groupId and its two modules.
pub const ROOT_POM: &str = "<project>\n  <groupId>com.example</groupId>\n  <artifactId>parent</artifactId>\n  <version>1.0-SNAPSHOT</version>\n  <modules>\n    <module>lib</module>\n    <module>app</module>\n  </modules>\n</project>\n";

/// A module's pom, which inherits its groupId from the root pom.
pub fn module_pom(name: &str) -> String {
    format!(
        "<project>\n  <parent>\n    <groupId>com.example</groupId>\n    <artifactId>parent</artifactId>\n    <version>1.0-SNAPSHOT</version>\n  </parent>\n  <artifactId>{name}</artifactId>\n</project>\n"
    )
}

/// The project for GitHub, with the `java` module given `params` (YAML after `java`), generated.
pub fn fixture(params: &str) -> FixtureRepo {
    fixture_for("github", "ubuntu-latest", params)
}

/// The project for `provider`, its job in `image`, generated.
pub fn fixture_for(provider: &str, image: &str, params: &str) -> FixtureRepo {
    let repo = files_for(provider, image, params);
    repo.generate();
    repo
}

/// The project `fixture_for` generates, not generated.
pub fn files_for(provider: &str, image: &str, params: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: {provider}\n"))
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: {image}\nmodules:\n  - java{params}\ninputs: [\"lib/src/**\", \"app/src/**\"]\nsteps:\n  - run:\n      name: {BUILD}\n      command: mvn -pl app install\n  - run:\n      name: Run tests\n      command: echo tested\n"
            ),
        )
        .write(".java-version", "21\n")
        .write("pom.xml", ROOT_POM)
        .write("lib/pom.xml", &module_pom("lib"))
        .write("app/pom.xml", &module_pom("app"))
        .write("lib/src/Greeting.txt", "hello from the first lib\n")
        .write("app/src/App.txt", "app\n");
    repo
}

/// A fake `mvn` for `mvn -pl app install`. Like a build whose reactor doesn't hold `lib`, it
/// takes `com.example:lib` from the local repository when that has it; otherwise it builds `lib`
/// from the workspace (as `-am` would). Then it installs both, as `install` does. It downloads a
/// third-party dependency and one in the project's own groupId when the repository lacks them. It
/// also writes a third-party SNAPSHOT and the markers Maven leaves beside downloads, and says which
/// of those came back from the cache.
const FAKE_MVN: &str = r#"set -eu
repo="$HOME/.m2/repository"
lib="$repo/com/example/lib/1.0-SNAPSHOT/lib-1.0-SNAPSHOT.jar"
dep="$repo/org/thirdparty/dep/1.0/dep-1.0.jar"
if [ -f "$dep" ]; then
  echo "dep from the local repository"
else
  mkdir -p "$(dirname "$dep")"
  echo dep > "$dep"
  echo "downloaded dep"
fi
# A dependency in the project's own groupId that the project doesn't build.
util="$repo/com/example/util/1.0/util-1.0.jar"
if [ -f "$util" ]; then
  echo "util from the local repository"
else
  mkdir -p "$(dirname "$util")"
  echo util > "$util"
  echo "downloaded util"
fi
# Where dep came from. Without it Maven takes dep as installed locally, which any repository may
# serve, so the clean-up must leave it beside the restored jar.
origin="$repo/org/thirdparty/dep/1.0/_remote.repositories"
if [ -f "$origin" ]; then
  echo "dep's origin record from the local repository"
fi
echo origin > "$origin"
# A third-party SNAPSHOT, and the markers Maven writes beside downloads.
snapshot="$repo/org/thirdparty/nightly/2.0-SNAPSHOT/nightly-2.0-SNAPSHOT.jar"
for marker in "$snapshot" "$repo/org/thirdparty/absent/1.0/absent-1.0.jar.lastUpdated"; do
  if [ -f "$marker" ]; then
    echo "restored: ${marker#"$repo"/}"
  fi
  mkdir -p "$(dirname "$marker")"
  echo marker > "$marker"
done
if [ -f "$lib" ]; then
  echo "lib from the local repository: $(cat "$lib")"
  linked=$(cat "$lib")
else
  linked=$(cat lib/src/Greeting.txt)
  echo "lib built from the workspace: $linked"
fi
mkdir -p "$(dirname "$lib")" "$repo/com/example/app/1.0-SNAPSHOT"
echo "$linked" > "$lib"
echo "app linked against: $linked" > "$repo/com/example/app/1.0-SNAPSHOT/app-1.0-SNAPSHOT.jar"
echo "app linked against: $linked"
"#;

/// Writes Temurin's GA releases of feature `feature` as the Adoptium API lists them.
pub fn publish_temurin(dir: &Path, feature: u32, semvers: &[&str]) {
    let versions: Vec<serde_json::Value> = semvers
        .iter()
        .map(|semver| serde_json::json!({ "semver": semver, "major": feature }))
        .collect();
    std::fs::write(
        dir.join(format!("{feature}.json")),
        serde_json::json!({ "versions": versions }).to_string(),
    )
    .unwrap();
}

/// A simulator with only the fake `mvn`, for CircleCI.
pub fn circleci_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.provide_command("mvn", FAKE_MVN).unwrap();
    sim
}

/// A simulator with the fake `mvn`, setup-java stubbed, and Temurin 21's releases in a directory
/// held by the returned guard.
pub fn github_simulator(repo: &FixtureRepo) -> (Simulator, tempfile::TempDir) {
    let mut sim = simulator(repo);
    sim.stub_action("actions/setup-java", []);
    sim.provide_command("mvn", FAKE_MVN).unwrap();
    let releases = tempfile::tempdir().unwrap();
    publish_temurin(releases.path(), 21, &["21.0.13+9.0.LTS", "21.0.12+7.0.LTS"]);
    sim.runner_env(
        "CIGEN_TEMURIN_RELEASES_URL",
        &format!("file://{}", releases.path().display()),
    );
    (sim, releases)
}

/// `count` more reactor modules' names: `module001`, `module002`, ...
pub fn more_modules(count: usize) -> Vec<String> {
    (1..=count)
        .map(|index| format!("module{index:03}"))
        .collect()
}

/// Puts `modules` into the reactor beside `lib` and `app`, each with its pom, and generates.
pub fn with_modules<'a>(repo: &'a FixtureRepo, modules: &[String]) -> &'a FixtureRepo {
    let lines: String = modules
        .iter()
        .map(|module| format!("    <module>{module}</module>\n"))
        .collect();
    repo.write(
        "pom.xml",
        &ROOT_POM.replace(
            "    <module>app</module>\n",
            &format!("    <module>app</module>\n{lines}"),
        ),
    );
    for module in modules {
        repo.write(&format!("{module}/pom.xml"), &module_pom(module));
    }
    repo.generate()
}
