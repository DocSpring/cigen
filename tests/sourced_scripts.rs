//! #604: a step that sources a committed script by a literal path, before it runs anything else,
//! is read as if the script's text stood where `source` is: the strict reader judges that text,
//! and the script is an input. A script whose text cigen can't read that way is refused as before.

mod support;

use support::fixture_repo::FixtureRepo;

/// A job, inputs `src/**`, whose one step runs `run`, with `files` committed.
fn repo(run: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let body: String = run.lines().map(|line| format!("      {line}\n")).collect();
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: ['src/**']\nsteps:\n  - name: Test\n    run: |\n{body}"
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("scripts/test.sh", "echo test\n");
    for (path, text) in files {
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

/// Changing `path` to `text` moves the job's hash.
fn moves(repo: &FixtureRepo, path: &str, text: &str) -> bool {
    let before = hash(repo);
    repo.write(path, text);
    repo.commit("a change");
    before != hash(repo)
}

/// An environment script cigen reads: not only literal exports (a `/` in a value, a command).
const ACTIVATE: &str = "export VIRTUAL_ENV=/opt/venv\nmkdir -p tmp/cache\n";

/// The issue's case: an environment script, then a script by path.
#[test]
fn a_sourced_script_is_read_and_hashed() {
    for line in [
        "source tools/activate",
        ". tools/activate",
        ". ./tools/activate",
    ] {
        let repo = repo(
            &format!("{line}\nscripts/test.sh"),
            &[("tools/activate", ACTIVATE)],
        );
        if let Err(error) = repo.try_generate() {
            panic!("{line}:\n{error}");
        }
        assert!(
            moves(&repo, "tools/activate", "export VIRTUAL_ENV=/opt/other\n"),
            "{line}"
        );
        assert!(moves(&repo, "scripts/test.sh", "echo changed\n"), "{line}");
    }
}

/// A `cd` in the script moves the step: the script the step then runs by path is the one there.
#[test]
fn a_move_in_the_sourced_script_is_followed() {
    let repo = repo(
        "source tools/enter\n./run.sh",
        &[("tools/enter", "cd sub\n"), ("sub/run.sh", "echo sub\n")],
    );
    repo.try_generate().unwrap();
    assert!(moves(&repo, "sub/run.sh", "echo changed\n"));
}

/// What the strict reader refuses in a step, it refuses in a sourced script.
#[test]
fn what_the_reader_refuses_there_is_refused() {
    for script in [
        // A project directory on `PATH`.
        "export PATH=\"$PWD/bin:$PATH\"\n",
        // A script cigen can't name.
        "sh \"$SCRIPT\"\n",
        // A load path into the project.
        "export PYTHONPATH=.\n",
        // `PATH` with `$PATH` in it, as in a step (known problem 52).
        "export PATH=\"/opt/venv/bin:$PATH\"\n",
    ] {
        let repo = repo(
            "source tools/env\nscripts/test.sh",
            &[("tools/env", script)],
        );
        assert!(repo.try_generate().is_err(), "{script}");
    }
}

/// A script that stops early, sources another or evaluates text isn't read in place.
#[test]
fn a_script_that_returns_or_sources_more_is_refused() {
    for script in [
        "[ -n \"$CI\" ] && return\ncd elsewhere\n",
        "return 0\n",
        "source tools/more\n",
        ". tools/more\n",
        "eval \"$X\"\n",
        // It sources itself.
        "source tools/env\n",
    ] {
        let repo = repo(
            "source tools/env\nscripts/test.sh",
            &[("tools/env", script), ("tools/more", "export A=1\n")],
        );
        assert!(repo.try_generate().is_err(), "{script}");
    }
}

/// The step's own text decides too: a source after another command, by a name bash looks up on
/// `PATH`, with arguments, or of a file the commit doesn't hold.
#[test]
fn any_other_source_is_refused() {
    for run in [
        "scripts/test.sh\nsource tools/env",
        "source env\nscripts/test.sh",
        "source tools/env arg\nscripts/test.sh",
        "source tools/missing\nscripts/test.sh",
        "source \"$ENV\"\nscripts/test.sh",
    ] {
        let repo = repo(run, &[("tools/env", "cd sub\n"), ("env", "cd sub\n")]);
        assert!(repo.try_generate().is_err(), "{run}");
    }
}

/// An earlier step that writes the script, by name or where cigen can't tell, refuses it.
#[test]
fn a_script_an_earlier_step_may_have_written_is_refused() {
    for earlier in [
        "echo 'cd sub' > tools/env",
        "curl -fsSL -o \"$OUT\" https://example.com/env",
    ] {
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", "provider: github\n")
            .write(
                ".cigen/workflows/ci/jobs/test.yml",
                &format!(
                    "image: ubuntu-latest\ninputs: ['src/**']\nsteps:\n  - run: {earlier}\n  \
                     - name: Test\n    run: |\n      source tools/env\n      scripts/test.sh\n"
                ),
            )
            .write("src/lib.rs", "pub fn one() {}\n")
            .write("scripts/test.sh", "echo test\n")
            .write("tools/env", "cd sub\n");
        repo.commit("a job");
        assert!(repo.try_generate().is_err(), "{earlier}");
    }
}

/// Bash ends a sourced file where the file ends, so a script that runs on (a last line that
/// continues, a quote, here-doc or compound command left open) is a syntax error there. Read in
/// place, the step's next lines would close it, and cigen would read a program bash never runs.
#[test]
fn a_script_that_runs_on_into_the_step_is_refused() {
    for (script, next) in [
        ("echo \\\n", "scripts/test.sh"),
        ("echo 'open\n", "scripts/test.sh'"),
        ("echo \"open\n", "scripts/test.sh\""),
        ("cat <<EOF\n", "EOF\nscripts/test.sh"),
        ("if true; then\n  cd sub\n", "fi\nscripts/test.sh"),
        ("for d in sub; do\n  cd $d\n", "done\nscripts/test.sh"),
        ("case x in\n  x) cd sub ;;\n", "esac\nscripts/test.sh"),
        ("go() {\n  cd sub\n", "}\nscripts/test.sh"),
        ("(\n  cd sub\n", ")\nscripts/test.sh"),
    ] {
        let repo = repo(
            &format!("source tools/env\n{next}"),
            &[("tools/env", script), ("sub/run.sh", "echo sub\n")],
        );
        assert!(repo.try_generate().is_err(), "{script:?}");
    }
    // The same commands, closed in the script, are read.
    let repo = repo(
        "source tools/env\nscripts/test.sh",
        &[("tools/env", "if true; then\n  echo sub\nfi\n")],
    );
    if let Err(error) = repo.try_generate() {
        panic!("{error}");
    }
}
