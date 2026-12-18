//! #564: a write outside the project counts when what it leaves can differ between runs with the
//! same hash: a path built from a value cigen can't see (`touch "$OUT"`, a glob outside the
//! project, `DESTDIR=$X make install`), or a download to, or an edit of, a file outside the
//! project (`curl -o ~/.npmrc URL`, `sed -i … /etc/…`). Each of those makes the job always run. A
//! literal `touch`, `chmod`, `mkdir` or `rm` does the same on every run wherever it leads, so it
//! skips, and so do reads, install prefixes and build output outside the project.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::{fixture, step};

/// The job always runs, whatever refuses it.
const RUNS: &str = "this hash is used once";

fn explained(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Each of these may leave something different on each run with the same hash: the value, the
/// files a glob matches, the download, or the runner image's copy of the edited file.
#[test]
fn a_write_whose_result_can_change_always_runs() {
    for command in [
        "touch \"$OUT\"",
        "cd tools/sub && mkdir -p \"$DIR\"",
        "rm -rf \"$(cat list)\"",
        "rm -rf ~/.cache/*",
        "DESTDIR=$X make install",
        "curl -sSLo ~/.npmrc https://example.com/npmrc",
        "wget -qO /etc/apt/apt.conf.d/99x https://example.com/x",
        "sed -i s/a/b/ /etc/apt/apt.conf.d/99x",
        "sed -i s/a/b/ ~/.gitconfig",
    ] {
        let explained = explained(&fixture("", "", &step(&format!("'{command}'"))));
        assert!(explained.contains(RUNS), "{command}: {explained}");
    }
}

/// The issue's examples, and the over-refusals of #602's first round: each does the same on
/// every run, or only reads, or puts build output outside the project, so the job skips.
#[test]
fn a_write_that_does_the_same_on_every_run_skips() {
    for command in [
        "cd tools/sub && touch ../../../y",
        "cd tools/sub && mkdir -p ../../../y",
        "chmod +x ~/.local/bin/x",
        "touch /etc/y",
        "sudo rm -rf /usr/share/dotnet /opt/ghc",
        "rm -rf ~/.cache/pip",
        "chmod 600 ~/.ssh/id_rsa",
        "mkdir -m 700 -p ~/.ssh",
        "git config --global --add safe.directory /__w/repo/repo",
        "./configure --prefix=/usr/local",
        "cmake -B build -DCMAKE_INSTALL_PREFIX=/usr/local",
        "cargo build --target-dir /mnt/target",
        "python -m venv /opt/venv",
        "pytest --junitxml=/home/runner/report.xml",
        "find /usr -name libfoo.so",
        "jq . /etc/os-release",
        "java -jar /opt/tool.jar",
        "ldd /usr/bin/python3",
        "mvn -s /usr/share/maven/conf/settings.xml verify",
        "touch \"$RUNNER_TEMP/x\"",
        "chmod -R 0777 /__w/_temp/",
    ] {
        let repo = fixture("", "", &step(&format!("'{command}'")));
        // The script `./configure` runs.
        repo.write("configure", "echo configuring\n");
        let explained = explained(&repo);
        assert!(!explained.contains(RUNS), "{command}: {explained}");
    }
}

/// `/__w/_temp` is `RUNNER_TEMP` only in a container job; on a runner a download there lands
/// outside the project (#564 review).
#[test]
fn the_container_runner_temp_is_temporary_only_in_a_container_job() {
    let on_runner = "        github:\n          runs-on: ubuntu-latest\n";
    let step = step("'curl -sSLo /__w/_temp/x.tgz https://example.com/x.tgz'");
    assert!(!explained(&fixture("", "", &step)).contains(RUNS));
    assert!(explained(&fixture("", on_runner, &step)).contains(RUNS));
}
