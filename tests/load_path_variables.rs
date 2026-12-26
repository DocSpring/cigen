//! #592: a variable that points a program at the files it loads (`CLASSPATH`, `GEM_PATH`,
//! `PHPRC` and the rest) never lets a job skip when a project file it points at changes. Set in
//! a step, written to `$GITHUB_ENV` or named by a command input, a project path in one is
//! refused, so the job's hash can't miss the files it loads.

mod support;

use support::fixture_repo::FixtureRepo;

/// A job whose one step runs `run`, with only `src/**` as inputs, and `lib/Util.java` outside
/// them.
fn repo(run: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - name: Run tests\n    \
                 run: {run}\n"
            ),
        )
        .write("src/Main.java", "class Main {}\n")
        .write("lib/Util.java", "class Util {}\n");
    repo.commit("a job");
    repo
}

fn hash(repo: &FixtureRepo) -> Option<String> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).unwrap())
}

/// cigen refuses the step, or the job's hash moves when `lib/` changes: never a skip.
fn never_skips(run: &str) {
    let repo = repo(run);
    let Some(before) = hash(&repo) else {
        return;
    };
    repo.write("lib/Util.java", "class Util { int x; }\n");
    repo.commit("change lib");
    assert_ne!(Some(before), hash(&repo), "{run}");
}

#[test]
fn a_load_path_into_the_project_never_skips() {
    for (name, value) in [
        ("CLASSPATH", "lib"),
        ("GEM_PATH", "lib"),
        ("GEM_HOME", "lib"),
        ("JAVA_HOME", "lib"),
        ("GRADLE_USER_HOME", "lib"),
        ("PHPRC", "lib"),
        ("PHP_INI_SCAN_DIR", "lib"),
        ("LUA_PATH", "lib/?.lua"),
        ("LUA_CPATH", "lib/?.so"),
        ("LUA_PATH_5_4", "lib/?.lua"),
        ("R_LIBS", "lib"),
        ("R_LIBS_USER", "lib"),
        ("R_PROFILE_USER", "lib/Rprofile"),
        ("ERL_LIBS", "lib"),
        ("JULIA_LOAD_PATH", "lib"),
        ("JULIA_DEPOT_PATH", "lib"),
        ("GUILE_LOAD_PATH", "lib"),
        ("OCAMLPATH", "lib"),
        ("DOTNET_STARTUP_HOOKS", "lib/Hook.dll"),
        ("DOTNET_ADDITIONAL_DEPS", "lib"),
        ("PKG_CONFIG_PATH", "lib"),
        ("CPATH", "lib"),
        ("C_INCLUDE_PATH", "lib"),
        ("CPLUS_INCLUDE_PATH", "lib"),
        ("LIBRARY_PATH", "lib"),
        ("BUNDLE_APP_CONFIG", "lib"),
    ] {
        never_skips(&format!("{name}={value} make"));
        never_skips(&format!(
            "|\n      export {name}=\"$PWD/{value}\"\n      make"
        ));
        never_skips(&format!(
            "|\n      echo \"{name}=$GITHUB_WORKSPACE/{value}\" >> \"$GITHUB_ENV\""
        ));
    }
}

#[test]
fn flags_that_load_a_project_file_never_skip() {
    for (name, value) in [
        ("JAVA_OPTS", "-javaagent:lib/agent.jar"),
        ("JDK_JAVA_OPTIONS", "-javaagent:lib/agent.jar"),
        ("MAVEN_OPTS", "-javaagent:lib/agent.jar"),
        ("MAVEN_ARGS", "-f lib/pom.xml"),
        ("GRADLE_OPTS", "-javaagent:lib/agent.jar"),
        ("SBT_OPTS", "-javaagent:lib/agent.jar"),
        ("ERL_AFLAGS", "-pa lib"),
        ("ERL_ZFLAGS", "-pa lib"),
        ("ERL_FLAGS", "-pa lib"),
        ("JAVA_OPTS", "-cp lib"),
        ("JAVA_OPTS", "-classpath lib"),
        ("JAVA_TOOL_OPTIONS", "-Djava.class.path=lib"),
        ("_JAVA_OPTIONS", "-Djava.library.path=lib"),
    ] {
        never_skips(&format!("{name}=\"{value}\" make"));
    }
}

#[test]
fn code_run_at_startup_never_skips() {
    for (name, value) in [
        ("LUA_INIT", "@lib/init.lua"),
        ("LUA_INIT_5_4", "@lib/init.lua"),
        ("PERL5DB", "require 'lib/db.pl'"),
    ] {
        never_skips(&format!("{name}=\"{value}\" make"));
    }
}

/// The same variables outside the project, and a name of the user's own that ends in `PATH`,
/// are read: the job skips on its inputs.
#[test]
fn a_load_path_outside_the_project_or_a_name_of_ones_own_is_read() {
    for run in [
        "CLASSPATH=/usr/share/java/junit.jar make",
        "GEM_HOME=\"$HOME/.gem\" make",
        "JAVA_HOME=/usr/lib/jvm/temurin-21 make",
        "R_LIBS_USER=\"$HOME/R\" make",
        "REPORT_PATH=tmp/report.xml make",
        "JAVA_OPTS=\"-Xmx2g -Dfile.encoding=UTF-8\" make",
        "MAVEN_OPTS=\"-Dmaven.repo.local=$HOME/.m2/repository\" make",
        "JAVA_TOOL_OPTIONS=\"-Djava.library.path=/usr/lib/jni\" make",
        "GRADLE_OPTS=\"-Dorg.gradle.daemon=false\" make",
    ] {
        assert!(hash(&repo(run)).is_some(), "{run}");
    }
}
