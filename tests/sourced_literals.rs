//! #904: a trusted step that sources a script cigen reads in full (comments and
//! `export NAME=literal` only) hashes that script instead of every file (#903). Any other
//! script, or any other way of sourcing one, still hashes every file, so a change anywhere in
//! the project reruns the job.

mod support;

use support::fixture_repo::FixtureRepo;

const VERSIONS: &str = "# pins\nexport NODE_VERSION=22.11.0\nexport APP_RELEASE=\"2026.12\"\n";

/// `cigen hash --job test` in `repo`.
fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Whether changing `README.md`, which nothing but a hash of every file reads, moves the hash
/// of a job whose trusted step runs `script`, with `scripts/env.sh` holding `sourced` and
/// `files` beside it.
fn hashes_every_file(script: &str, sourced: &str, files: &[(&str, &str)]) -> bool {
    let repo = FixtureRepo::new();
    let run: String = (script.lines())
        .map(|line| format!("      {line}\n"))
        .collect();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - name: Run tests\n    \
                 trust_inputs: sets the versions\n    shell: bash\n    run: |\n{run}"
            ),
        )
        .write("scripts/env.sh", sourced)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("deploy/app.txt", "app\n")
        .write("README.md", "# fixture\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
    let before = hash(&repo);
    repo.write("README.md", "# changed\n");
    repo.commit("change the readme");
    before != hash(&repo)
}

#[test]
fn a_script_of_literal_exports_is_hashed_in_place_of_every_file() {
    for script in [
        "source scripts/env.sh\nmake",
        ". ./scripts/env.sh\nmake",
        "source \"scripts/env.sh\"\nmake",
        "set -e\nsource scripts/env.sh\nmake",
    ] {
        assert!(!hashes_every_file(script, VERSIONS, &[]), "{script}");
    }
    // Comments and blank lines only.
    assert!(!hashes_every_file(
        "source scripts/env.sh",
        "# nothing\n\n",
        &[]
    ));
}

#[test]
fn a_change_to_the_sourced_script_moves_the_hash() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - name: Run tests\n    \
             trust_inputs: sets the versions\n    shell: bash\n    run: |\n      \
             source scripts/env.sh\n      make\n",
        )
        .write("scripts/env.sh", VERSIONS)
        .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("a job");
    let before = hash(&repo);
    repo.write("scripts/env.sh", "export NODE_VERSION=23.0.0\n");
    repo.commit("bump node");
    assert_ne!(before, hash(&repo));
}

/// Each form the issue refuses, and each odd one, hashes every file.
#[test]
fn any_other_sourced_script_hashes_every_file() {
    for sourced in [
        "export PYTHONPATH=.\n",
        "export A=a:.\n",
        "export CONF_DIR=..\n",
        "cd deploy\n",
        "pushd deploy\n",
        "popd\n",
        "export DOCKER_BUILDKIT=0\n",
        "export BUILDKIT_PROGRESS=plain\n",
        "export COMPOSE_FILE=other\n",
        "export PATH=bin\n",
        "docker() { command docker build other; }\n",
        "alias make=true\n",
        "source scripts/other.sh\n",
        ". ./scripts/other.sh\n",
        "eval x\n",
        "echo hi\n",
        "NODE_VERSION=1\n",
        "export NODE_VERSION=$(cat .tool-version)\n",
        "export NODE_VERSION=`cat .tool-version`\n",
        "export NODE_VERSION=$V\n",
        "export NODE_VERSION=a\\b\n",
        "export APP=deploy/app.txt\n",
        "export APP=deploy\n",
        "export A=1 B=2\n",
        "if true; then export A=1; fi\n",
        "export A=1\r\n",
    ] {
        let files = [("scripts/other.sh", "cd deploy\n")];
        assert!(
            hashes_every_file("source scripts/env.sh\nmake", sourced, &files),
            "{sourced:?}"
        );
    }
}

/// Each way of sourcing cigen doesn't read hashes every file, even for a script it reads.
#[test]
fn any_other_way_of_sourcing_hashes_every_file() {
    for script in [
        // A path cigen can't name, or that bash looks up on `PATH` first.
        "source $DIR/env.sh",
        "source scripts/*.sh",
        "source env.sh",
        "source scripts/../scripts/env.sh",
        "source /home/runner/work/env.sh",
        "source ~/env.sh",
        // A file the commit doesn't hold.
        "source scripts/missing.sh",
        // A leader, an assignment, a redirection or arguments.
        "if true; then source scripts/env.sh; fi",
        "FOO=1 source scripts/env.sh",
        "source scripts/env.sh > /dev/null",
        "source scripts/env.sh extra",
        "builtin source scripts/env.sh",
        // Any other command before it.
        "make\nsource scripts/env.sh",
        // An `eval` beside it.
        "source scripts/env.sh\neval \"$CMD\"",
        // The step may write it first.
        "echo 'cd deploy' > scripts/env.sh\nsource scripts/env.sh",
        "cp scripts/other.sh scripts/env.sh\nsource scripts/env.sh",
        // A move before it: the file may be another one.
        "cd deploy\nsource scripts/env.sh",
    ] {
        let files = [("scripts/other.sh", "cd deploy\n")];
        assert!(
            hashes_every_file(&format!("{script}\nmake"), VERSIONS, &files),
            "{script}"
        );
    }
}

/// A file an earlier step wrote, or may have written, may not be the one the commit holds.
#[test]
fn a_script_an_earlier_step_wrote_hashes_every_file() {
    for earlier in [
        "  - run: printf 'cd deploy\\n' > scripts/env.sh\n",
        "  - uses: actions/download-artifact@v4\n    with:\n      path: scripts\n",
    ] {
        assert!(earlier_step_hashes_every_file(earlier), "{earlier}");
    }
}

/// Whether a README change moves the hash of a job whose trusted step sources a script of
/// literal exports after the step `earlier`.
fn earlier_step_hashes_every_file(earlier: &str) -> bool {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n{earlier}  \
                 - name: Run tests\n    trust_inputs: sets the versions\n    shell: bash\n    run: |\n      \
                 source scripts/env.sh\n      make\n"
            ),
        )
        .write("scripts/env.sh", VERSIONS)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("README.md", "# fixture\n");
    repo.commit("a job");
    let before = hash(&repo);
    repo.write("README.md", "# changed\n");
    repo.commit("change the readme");
    before != hash(&repo)
}

/// A step cigen reads in full but for the `source` line now reads, strict as it is: no trust
/// needed, and the script is its input.
#[test]
fn a_strict_step_that_sources_a_script_of_literal_exports_reads() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - run: |\n      \
             source scripts/env.sh\n      sh tools/check.sh\n",
        )
        .write("scripts/env.sh", VERSIONS)
        .write("tools/check.sh", "echo ok\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("README.md", "# fixture\n");
    repo.commit("a job");
    let first = hash(&repo);
    repo.write("README.md", "# changed\n");
    repo.commit("change the readme");
    let readme = hash(&repo);
    assert_eq!(first, readme);
    repo.write("scripts/env.sh", "export NODE_VERSION=23.0.0\n");
    repo.commit("bump node");
    assert_ne!(readme, hash(&repo));
}

/// A sourced link may lead anywhere a later commit points it: only a plain file is read.
#[cfg(unix)]
#[test]
fn a_sourced_link_hashes_every_file() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - name: Run tests\n    \
             trust_inputs: sets the versions\n    shell: bash\n    run: |\n      \
             source scripts/env.sh\n      make\n",
        )
        .write("pins/versions.sh", VERSIONS)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("README.md", "# fixture\n");
    std::fs::create_dir_all(repo.path().join("scripts")).unwrap();
    std::os::unix::fs::symlink("../pins/versions.sh", repo.path().join("scripts/env.sh")).unwrap();
    repo.commit("a job");
    let before = hash(&repo);
    repo.write("README.md", "# changed\n");
    repo.commit("change the readme");
    assert_ne!(before, hash(&repo));
}
