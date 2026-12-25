//! A name in another letter case (`sh tools/B.sh` beside `tools/b.sh`) leads the
//! environment-file search to the other file only on a runner whose file system ignores case
//! (#570). A job whose every run is on Linux doesn't follow it, so a word in prose (`changes` in
//! a docstring) doesn't reach a file such as `CHANGES`. A job cigen can't place on Linux still
//! follows it: a matrix over Linux and macOS, a runner from an expression, any self-hosted
//! runner (its workspace may fold case), and a CircleCI executor for macOS, a self-hosted one or
//! one it can't read.

mod support;

use support::fixture_repo::FixtureRepo;

const WRITER: &str = "echo \"$PWD/bin\" >> \"$GITHUB_PATH\"\n";

/// A job whose first step runs `tools/a.sh`, which runs `tools/B.sh`; only `tools/b.sh` exists
/// and writes `$GITHUB_PATH`. A later step runs `make`, and `bin/make` is what the write would
/// put first.
fn repo(provider: &str, job: &str, extra: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: {provider}\n"))
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!("{job}inputs: ['src/**']\nsteps:\n  - run: sh tools/a.sh\n  - run: make\n"),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/a.sh", "sh tools/B.sh\n")
        .write("tools/b.sh", WRITER)
        .write("bin/make", "#!/bin/sh\necho not make\n");
    for (path, text) in extra {
        repo.write(path, text);
    }
    repo.commit("a job");
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Whether the search followed `tools/B.sh` to the writer: editing `bin/make` moves the hash.
fn followed(provider: &str, job: &str, extra: &[(&str, &str)]) -> bool {
    let repo = repo(provider, job, extra);
    let before = hash(&repo);
    repo.write("bin/make", "#!/bin/sh\necho changed\n");
    repo.commit("an edit");
    before != hash(&repo)
}

const MATRIX: &str = "github:\n  runs-on: ${{ matrix.os }}\n  strategy:\n    matrix:\n      os: ";

#[test]
fn linux_jobs_on_github_dont_follow_another_case() {
    for job in [
        "",
        "image: ubuntu-latest\n",
        "image: ubuntu-24.04-arm\n",
        "github:\n  runs-on: ubuntu-26.04\n",
        "image: node:22\n",
        "github:\n  runs-on: ubuntu-latest\n  container: node:22\n",
        &format!("{MATRIX}[ubuntu-latest, ubuntu-24.04-arm]\n"),
    ] {
        assert!(!followed("github", job, &[]), "{job}");
    }
}

#[test]
fn jobs_that_may_not_be_on_linux_follow_another_case() {
    for job in [
        "image: macos-latest\n",
        "image: windows-latest\n",
        &format!("{MATRIX}[ubuntu-latest, macos-latest]\n"),
        "github:\n  runs-on: ${{ vars.RUNNER }}\n",
        "runner_platform: macos\ngithub:\n  runs-on: ${{ vars.RUNNER }}\n",
        "github:\n  runs-on: [self-hosted, mac-mini]\n",
        "github:\n  runs-on: self-hosted\n",
        // A self-hosted Linux runner's workspace may fold case (ext4's casefold, a mount from a
        // Mac), and a stated platform names only the OS.
        "github:\n  runs-on: [self-hosted, linux, x64]\n",
        "runner_platform: linux\ngithub:\n  runs-on: ${{ vars.RUNNER }}\n",
        "github:\n  runs-on: [self-hosted, linux]\n  container: node:22\n",
        "github:\n  runs-on:\n    group: builders\n",
    ] {
        assert!(followed("github", job, &[]), "{job}");
    }
}

#[test]
fn circleci_jobs_by_executor() {
    let executors = "circleci:\n  executors:\n    lin:\n      docker:\n        - image: cimg/base:current\n    mac:\n      macos:\n        xcode: 16.0.0\n";
    for (job, top, follows) in [
        ("", "", false),
        ("image: cimg/base:current\n", "", false),
        (
            "circleci:\n  machine:\n    image: ubuntu-2404:current\n",
            "",
            false,
        ),
        ("circleci:\n  executor: lin\n", executors, false),
        ("circleci:\n  macos:\n    xcode: 16.0.0\n", "", true),
        (
            "circleci:\n  resource_class: macos.m1.medium.gen1\n",
            "",
            true,
        ),
        (
            "circleci:\n  machine:\n    image: windows-server-2022-gui:current\n",
            "",
            true,
        ),
        ("circleci:\n  executor: mac\n", executors, true),
        ("circleci:\n  executor: tools/default\n", "", true),
        (
            "circleci:\n  resource_class: << pipeline.parameters.class >>\n",
            "",
            true,
        ),
        (
            "circleci:\n  machine: true\n  resource_class: team/linux-box\n",
            "",
            true,
        ),
        ("circleci:\n  machine: true\n", "", false),
    ] {
        let provider = format!("circleci\n{top}");
        assert_eq!(followed(&provider, job, &[]), follows, "{job}{top}");
    }
}

/// A workflow's `runs_on` is the runner of a job that names none.
#[test]
fn a_workflows_runner() {
    let on = |runs_on: &str| {
        let workflow = format!("runs_on: {runs_on}\n");
        followed(
            "github",
            "",
            &[(".cigen/workflows/ci/config.yml", workflow.as_str())],
        )
    };
    assert!(!on("ubuntu-26.04-arm"));
    assert!(on("macos-15"));
}

/// A job on both providers is case-sensitive only when both runs are on Linux.
#[test]
fn both_providers_need_linux() {
    let both = "[github, circleci]";
    assert!(!followed(
        both,
        "image: cimg/base:current\ngithub:\n  runs-on: ubuntu-latest\n",
        &[]
    ));
    assert!(followed(
        both,
        "github:\n  runs-on: ubuntu-latest\ncircleci:\n  macos:\n    xcode: 16.0.0\n",
        &[]
    ));
}

/// A file named in its own case is still followed on Linux.
#[test]
fn the_same_case_is_followed_on_linux() {
    assert!(followed(
        "github",
        "image: ubuntu-latest\n",
        &[("tools/a.sh", "sh tools/b.sh\n")]
    ));
}

/// Two jobs that run the same script, one on macOS and one on Linux, read in one run: the Linux
/// job's search doesn't take the macOS job's cached answer, nor the reverse.
#[test]
fn a_macos_job_beside_a_linux_job() {
    let job = |image: &str| {
        format!(
            "image: {image}\ninputs: ['src/**']\nsteps:\n  - run: sh tools/a.sh\n  - run: python3 tools/x.py\n"
        )
    };
    for (first, second) in [("amac", "test"), ("test", "zmac")] {
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", "provider: github\n")
            .write(
                &format!(".cigen/workflows/ci/jobs/{first}.yml"),
                &job(if first == "test" {
                    "ubuntu-latest"
                } else {
                    "macos-latest"
                }),
            )
            .write(
                &format!(".cigen/workflows/ci/jobs/{second}.yml"),
                &job(if second == "test" {
                    "ubuntu-latest"
                } else {
                    "macos-latest"
                }),
            )
            .write("src/lib.rs", "pub fn one() {}\n")
            .write("tools/a.sh", "sh tools/B.sh\n")
            .write("tools/b.sh", WRITER)
            .write("tools/x.py", "print(1)\n");
        repo.commit("two jobs");
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["validate"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout).to_string()
            + &String::from_utf8_lossy(&output.stderr);
        let mac = if first == "test" { second } else { first };
        assert!(text.contains(&format!("jobs.{mac}.")), "{text}");
        assert!(!text.contains("jobs.test."), "{text}");
    }
}
