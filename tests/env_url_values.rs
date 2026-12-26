//! #586, relaxation 2: a `$GITHUB_ENV` line may hand later steps a URL built from a value the step
//! computes, when the value is trimmed to a set of safe characters
//! (`echo "S3=http://127.0.0.1:${port%%[!0-9]*}" >> "$GITHUB_ENV"`). GitHub reads the file line by
//! line, so a plain `$port` holding a line break could set any variable for later steps; the trim
//! leaves only characters from its class. A URL names no file in the checkout.

mod support;

use support::fixture_repo::FixtureRepo;

/// A job whose first step runs `first`, then `sh tools/run.sh`.
fn repo(first: &str) -> FixtureRepo {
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
        .write("tools/run.sh", "echo one\n");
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

fn line(value: &str) -> String {
    format!("port=$(shuf -n 1 -i 2000-9000)\necho \"S3={value}\" >> \"$GITHUB_ENV\"")
}

#[test]
fn a_url_with_a_trimmed_value_is_read() {
    for value in [
        "http://127.0.0.1:${port%%[!0-9]*}",
        "https://localhost:${port%%[!0-9]*}/bucket",
        "http://${host%%[!0-9A-Za-z._:-]*}:${port%%[!0-9]*}",
        "http://$HOME:${port%%[!0-9]*}",
    ] {
        let repo = repo(&line(value));
        if let Err(error) = repo.try_generate() {
            panic!("{value}\n{error}");
        }
        let before = hash(&repo);
        repo.write("tools/run.sh", "echo two\n");
        repo.commit("an edit");
        assert_ne!(before, hash(&repo), "{value}");
    }
}

/// Any other value, scheme, class or name is refused.
#[test]
fn any_other_url_value_is_refused() {
    for value in [
        // May hold a line break.
        "http://127.0.0.1:$port",
        "http://127.0.0.1:${port}",
        "http://127.0.0.1:$(cat port.txt)",
        "http://127.0.0.1:`cat port.txt`",
        "http://127.0.0.1:$((port+1))",
        "http://127.0.0.1:${port:-1}",
        "http://127.0.0.1:${port%[!0-9]*}",
        "http://127.0.0.1:${port##[!0-9]*}",
        // A class that lets through `/`, `=`, a space or what the locale says.
        "http://127.0.0.1:${port%%[!0-9/]*}",
        "http://127.0.0.1:${port%%[!0-9=]*}",
        "http://127.0.0.1:${port%%[!0-9 ]*}",
        "http://127.0.0.1:${port%%[![:digit:]]*}",
        "http://127.0.0.1:${port%%[!-0-9]*}",
        // Not a literal web scheme.
        "$SCHEME://127.0.0.1:${port%%[!0-9]*}",
        "file:///tmp/${port%%[!0-9]*}",
        "127.0.0.1:${port%%[!0-9]*}",
    ] {
        assert!(repo(&line(value)).try_generate().is_err(), "{value}");
    }
    for first in [
        // A name that changes what later steps run or load.
        "port=$(shuf -n 1 -i 2000-9000)\necho \"BASH_ENV=http://h:${port%%[!0-9]*}\" >> \"$GITHUB_ENV\"",
        "port=$(shuf -n 1 -i 2000-9000)\necho \"LD_PRELOAD=http://h:${port%%[!0-9]*}\" >> \"$GITHUB_ENV\"",
        "port=$(shuf -n 1 -i 2000-9000)\necho \"PATH=http://h:${port%%[!0-9]*}\" >> \"$GITHUB_ENV\"",
        // A script bash sources in each later step.
        "port=$(shuf -n 1 -i 2000-9000)\necho \"export S3=http://h:${port%%[!0-9]*}\" >> \"$BASH_ENV\"",
    ] {
        assert!(repo(first).try_generate().is_err(), "{first}");
    }
}

/// Anywhere else, the trim is a value cigen can't see, as `$port` is.
#[test]
fn a_trimmed_value_elsewhere_stays_unseen() {
    for first in [
        "sh \"tools/${name%%[!a-z]*}.sh\"",
        "${tool%%[!a-z]*} build",
        "cd \"${dir%%[!a-z]*}\"",
    ] {
        assert!(repo(first).try_generate().is_err(), "{first}");
    }
}

/// What bash writes: one line, whatever `$port` holds.
#[test]
fn the_trim_writes_one_line_in_bash() {
    let output = std::process::Command::new("bash")
        .args([
            "-c",
            "port=$'1\\nBASH_ENV=./x.sh'; echo \"S3=http://h:${port%%[!0-9]*}\"",
        ])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "S3=http://h:1\n");
}
