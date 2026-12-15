//! #780: a Markdown file reached through another file's text is searched for `$GITHUB_PATH`,
//! `$GITHUB_ENV` and `$BASH_ENV` itself, but the names inside it aren't followed: a doc isn't
//! run, so neither is what it links to. One a script runs (`sh x.md`) is followed as before.

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen validate` for a job that runs `first`, then `./tools/check.sh`, with the files given.
/// `tools/w.sh` writes `$BASH_ENV`.
fn validate(first: &str, files: &[(&str, &str)]) -> (bool, String) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['**']\n        steps:\n          - run: {first:?}\n          \
             - run: ./tools/check.sh\n"
        ),
    )
    .write("tools/w.sh", "echo \"export V=1\" >> \"$BASH_ENV\"\n")
    .write("tools/check.sh", "echo ok\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.success(), stderr)
}

/// Refused for what the first step leaves: the env-file reason itself.
fn refused(first: &str, files: &[(&str, &str)]) {
    let (valid, stderr) = validate(first, files);
    assert!(
        !valid && stderr.contains("it runs a file that writes"),
        "{first} {files:?}: {stderr}"
    );
}

#[test]
fn a_doc_a_script_mentions_isnt_followed() {
    for doc in ["docs/x.md", "docs/x.markdown"] {
        let note = format!("# See {doc}\necho setting up\n");
        let (valid, stderr) = validate(
            "sh tools/a.sh",
            &[("tools/a.sh", &note), (doc, "Run tools/w.sh first\n")],
        );
        assert!(valid, "{doc}: {stderr}");
    }
}

#[test]
fn a_doc_a_comment_mentions_isnt_followed() {
    for note in [
        "  # See docs/x.md\n",
        "// See docs/x.md\nconsole.log(1)\n",
        "#!/bin/sh\n# Setup: docs/x.md\necho ok\n",
    ] {
        let (valid, stderr) = validate(
            "sh tools/a.sh",
            &[
                ("tools/a.sh", note),
                ("docs/x.md", "Run tools/w.sh first\n"),
            ],
        );
        assert!(valid, "{note:?}: {stderr}");
    }
}

#[test]
fn a_doc_a_task_runner_file_mentions_isnt_followed() {
    let (valid, stderr) = validate(
        "rake check",
        &[
            (
                "Rakefile",
                "# Each task is in docs/tasks.md\ntask :check do\nend\n",
            ),
            ("docs/tasks.md", "Setup is in [the notes](notes.md).\n"),
            ("docs/notes.md", "Run tools/w.sh first\n"),
        ],
    );
    assert!(valid, "{stderr}");
}

#[test]
fn a_doc_a_script_runs_is_followed() {
    for run in [
        "sh docs/x.md",
        "bash docs/x.md",
        "source docs/x.md",
        ". docs/x.md",
        "bash -e docs/x.md",
        "echo go && sh docs/x.md",
        // Forms a loose reading takes for a mention: any line naming the doc with a run token
        // follows it.
        "bash < docs/x.md",
        "cat docs/x.md | sh",
        "sh -c \"$(cat docs/x.md)\"",
        "system(\"bash\", \"docs/x.md\")",
        "load \"docs/x.md\"",
        "eval File.read(\"docs/x.md\")",
        "xargs sh < docs/x.md",
        "ruby docs/x.md",
        "X=`cat docs/x.md`",
        // A run a line can't show on its own: only a comment line is a mention (#782 r2).
        "bash \\\n    docs/x.md",
        "./docs/x.md",
        "t = File.read(\"docs/x.md\")\neval t",
    ] {
        let script = format!("{run}\n");
        refused(
            "sh tools/a.sh",
            &[("tools/a.sh", &script), ("docs/x.md", "tools/w.sh\n")],
        );
    }
}

#[test]
fn a_doc_that_names_an_environment_file_itself_still_counts() {
    refused(
        "sh tools/a.sh",
        &[
            ("tools/a.sh", "# See docs/x.md\n"),
            (
                "docs/x.md",
                "The setup adds the toolchain to `$BASH_ENV`.\n",
            ),
        ],
    );
}

#[test]
fn a_writer_named_beside_the_doc_is_still_found() {
    refused(
        "sh tools/a.sh",
        &[
            ("tools/a.sh", "# See docs/x.md and tools/w.sh\n"),
            ("docs/x.md", "Nothing here.\n"),
        ],
    );
    refused(
        "rake check",
        &[
            (
                "Rakefile",
                "# See docs/tasks.md; tools/w.sh sets up.\ntask :check do\nend\n",
            ),
            ("docs/tasks.md", "Nothing here.\n"),
        ],
    );
}

/// A doc the step's own text names is named, not reached through another file: followed as
/// before.
#[test]
fn a_doc_the_step_names_is_followed() {
    refused(
        "echo see docs/x.md",
        &[("docs/x.md", "Run tools/w.sh first\n")],
    );
}
