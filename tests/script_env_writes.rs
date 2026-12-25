//! #586, relaxation 1: a script a step names whose writes to `$GITHUB_ENV` are each a line the
//! step could write itself is read as the step's own, so later steps are read too. Any other
//! mention leaves the job refused, as before.

mod support;

use support::fixture_repo::FixtureRepo;

/// A job whose first step runs `first`, then `sh tools/run.sh`, with `tools/s3.sh` holding
/// `script`.
fn repo(first: &str, script: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: ['src/**']\nsteps:\n  - run: {}\n  - run: sh tools/run.sh\n",
                serde_json::to_string(first).unwrap()
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/run.sh", "echo one\n")
        .write("tools/other.sh", "echo other\n")
        .write("tools/s3.sh", script);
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

fn moves(repo: &FixtureRepo, path: &str) -> bool {
    let before = hash(repo);
    repo.write(path, "echo changed\n");
    repo.commit("an edit");
    before != hash(repo)
}

const RUNS: [&str; 2] = ["sh tools/s3.sh", ". tools/s3.sh\nsh tools/other.sh"];

/// The shape in the issue: a guard and a brace group of plain lines.
const S3: &str = "#!/bin/sh\nset -eu\nport=9000\nstart-server \"$port\"\n\
                  if [ -n \"${GITHUB_ENV:-}\" ]; then\n  \
                  { echo \"S3_REGION=us-east-1\"; echo \"S3_DIR=$HOME/s3\"; } >>\"$GITHUB_ENV\"\nfi\n";

/// A check that the variable is set, then a write inside a wait loop, run by name (sourced, the
/// step grammar reads the whole script, and the loop isn't a step it reads).
const WAITS: &str = "#!/bin/sh\nset -eu\n\n: \"${GITHUB_ENV:?}\"\n\nmkdir -p /tmp/sock\n\
                     for _ in $(seq 1 60); do\n  \
                     if [ -S \"/tmp/sock/.s.5432\" ] &&\n    pg_isready --quiet; then\n    \
                     echo \"DB_SOCKET=/tmp/sock\" >>\"$GITHUB_ENV\"\n    exit 0\n  fi\n  sleep 1\ndone\n\
                     exit 1\n";

#[test]
fn a_check_that_the_variable_is_set_reads_as_nothing() {
    let repo = repo(RUNS[0], WAITS);
    if let Err(error) = repo.try_generate() {
        panic!("{error}");
    }
    assert!(moves(&repo, "tools/run.sh"));
    assert!(moves(&repo, "tools/s3.sh"));
    // A value other than a literal message may run a command.
    let computed = WAITS.replace(":?}", ":?$(sh tools/other.sh)}");
    assert!(repo_refused(&computed), "{computed}");
}

/// Whether the job is refused with `tools/s3.sh` holding `script`, run by name.
fn repo_refused(script: &str) -> bool {
    repo(RUNS[0], script).try_generate().is_err()
}

#[test]
fn a_script_whose_writes_a_step_could_make_is_read() {
    for first in RUNS {
        for script in [
            S3,
            "echo A=1 >> \"$GITHUB_ENV\"\n",
            "echo \"$HOME/bin\" >> \"$GITHUB_PATH\"\n",
        ] {
            let repo = repo(first, script);
            if let Err(error) = repo.try_generate() {
                panic!("{first}\n{script}\n{error}");
            }
            assert!(moves(&repo, "tools/run.sh"), "{first}\n{script}");
            assert!(moves(&repo, "tools/s3.sh"), "{first}\n{script}");
        }
    }
    // Sourced, the rest of the step is read after it.
    let repo = repo(RUNS[1], S3);
    assert!(moves(&repo, "tools/other.sh"));
}

#[test]
fn any_other_mention_stays_refused() {
    for first in RUNS {
        for script in [
            "echo \"A=$port\" >> \"$GITHUB_ENV\"\n",
            "echo A=$(cat x) >> \"$GITHUB_ENV\"\n",
            "echo A=`cat x` >> \"$GITHUB_ENV\"\n",
            "echo A=$((port+1)) >> \"$GITHUB_ENV\"\n",
            "echo BASH_ENV=./x.sh >> \"$GITHUB_ENV\"\n",
            "tee -a \"$GITHUB_ENV\" < x\n",
            "exec 3>>\"$GITHUB_ENV\"\necho A=1 >&3\n",
            "f=$GITHUB_ENV\necho A=1 >> \"$f\"\n",
            "cp x \"$GITHUB_ENV\"\n",
            "echo() { printf '%s\\n' \"$X\"; }\necho A=1 >> \"$GITHUB_ENV\"\n",
            "cat <<EOF >> \"$GITHUB_ENV\"\nA=1\nEOF\n",
            // A write on a line that doesn't name the file, or a file moved under later lines
            // (#586 review).
            "v=GITHUB_ENV\necho BASH_ENV=./x.sh >> \"${!v}\"\n",
            "echo A=1 >> \"$GITHUB_ENV\"\nv=GITHUB_EN; v=${v}V\necho LD_PRELOAD=./x.so >> \"${!v}\"\n",
            "echo A=1 >> \"$GITHUB_ENV\"\np=$RUNNER_TEMP/_runner_file_commands\necho LD_PRELOAD=./x.so >> \"$p/set_env_x\"\n",
            "export GITHUB_ENV=/tmp/env\necho A=1 >> \"$GITHUB_ENV\"\n",
            "GITHUB_ENV=/tmp/env\necho A=1 >> \"$GITHUB_ENV\"\n",
            // A file it runs in turn that writes one.
            "echo A=1 >> \"$GITHUB_ENV\"\nsh tools/more.sh\n",
        ] {
            let repo = repo(first, script);
            repo.write("tools/more.sh", "cat x >> \"$GITHUB_ENV\"\n");
            repo.commit("more");
            let error = repo
                .try_generate()
                .expect_err(&format!("{first}\n{script}"));
            assert!(error.contains("GITHUB_ENV"), "{first}\n{script}\n{error}");
        }
    }
}

/// The two shapes read in a step's own text too, and only with lines the step could write.
#[test]
fn a_guard_and_a_brace_group_read_in_the_step() {
    for first in [
        "if [ -n \"${GITHUB_ENV:-}\" ]; then\n  echo A=1 >> \"$GITHUB_ENV\"\nfi",
        "{ echo A=1; echo \"B=$HOME/b\"; } >> \"$GITHUB_ENV\"",
    ] {
        let repo = repo(first, "echo s3\n");
        if let Err(error) = repo.try_generate() {
            panic!("{first}\n{error}");
        }
        assert!(moves(&repo, "tools/run.sh"), "{first}");
    }
    for first in [
        "if [ -n \"${GITHUB_ENV:-}\" ]; then\n  cat x >> \"$GITHUB_ENV\"\nfi",
        "{ echo A=1; cat x; } >> \"$GITHUB_ENV\"",
        "{ echo BASH_ENV=./x.sh; } >> \"$GITHUB_ENV\"",
    ] {
        assert!(repo(first, "echo s3\n").try_generate().is_err(), "{first}");
    }
}
