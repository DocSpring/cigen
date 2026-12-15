//! #793: a file another file only mentions is searched for `$GITHUB_PATH`, `$GITHUB_ENV` and
//! `$BASH_ENV` itself, but the names inside it aren't followed. A `package.json`'s data keys
//! (`sideEffects`, `files`, the dependency maps) only mention what they name, and so does a
//! string or a docstring naming a Markdown file in a Python, Ruby or JavaScript file that runs
//! nothing it reads.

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

fn read(first: &str, files: &[(&str, &str)]) {
    let (valid, stderr) = validate(first, files);
    assert!(valid, "{first} {files:?}: {stderr}");
}

/// Refused for what the first step leaves: the env-file reason itself.
fn refused(first: &str, files: &[(&str, &str)]) {
    let (valid, stderr) = validate(first, files);
    assert!(
        !valid && stderr.contains("it runs a file that writes"),
        "{first} {files:?}: {stderr}"
    );
}

/// `src/a.js`, whose string names the writer.
const NAMES_THE_WRITER: (&str, &str) = ("src/a.js", "export const setup = \"tools/w.sh\";\n");

fn package(json: &str) -> (&'static str, String) {
    ("package.json", json.to_string())
}

fn npm(json: &str, more: &[(&str, &str)]) -> Vec<(String, String)> {
    let (path, text) = package(json);
    let mut files = vec![(path.to_string(), text)];
    files.extend(more.iter().map(|(p, t)| (p.to_string(), t.to_string())));
    files
}

fn as_refs(files: &[(String, String)]) -> Vec<(&str, &str)> {
    files
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect()
}

#[test]
fn a_file_a_package_names_as_data_isnt_followed() {
    for json in [
        r#"{"scripts":{"build":"echo ok"},"sideEffects":["src/a.js"]}"#,
        r#"{"scripts":{"build":"echo ok"},"files":["src/a.js"]}"#,
        r#"{"scripts":{"build":"echo ok"},"pnpm":{"overrides":{"a":"link:src/a.js"}}}"#,
    ] {
        read("npm run build", &as_refs(&npm(json, &[NAMES_THE_WRITER])));
    }
}

#[test]
fn a_file_a_package_runs_or_names_under_another_key_is_followed() {
    for json in [
        r#"{"scripts":{"build":"node src/a.js"}}"#,
        // A key cigen doesn't know, and one that runs code.
        r#"{"scripts":{"build":"echo ok"},"foo":["src/a.js"]}"#,
        r#"{"scripts":{"build":"echo ok"},"jest":{"setupFiles":["src/a.js"]}}"#,
        r#"{"scripts":{"build":"echo ok"},"main":"src/a.js"}"#,
        // Named as data and run.
        r#"{"scripts":{"build":"node src/a.js"},"sideEffects":["src/a.js"]}"#,
        // Not JSON: every name is followed.
        "{\"scripts\":{\"build\":\"echo ok\"},\"sideEffects\":[\"src/a.js\"]\n",
    ] {
        refused("npm run build", &as_refs(&npm(json, &[NAMES_THE_WRITER])));
    }
}

#[test]
fn a_file_a_package_names_as_data_is_still_searched_itself() {
    let json = r#"{"scripts":{"build":"echo ok"},"sideEffects":["src/a.js"]}"#;
    refused(
        "npm run build",
        &as_refs(&npm(
            json,
            &[("src/a.js", "process.env.GITHUB_ENV; // \"$GITHUB_ENV\"\n")],
        )),
    );
}

const DOC: (&str, &str) = ("docs/x.md", "Run tools/w.sh first\n");

#[test]
fn a_doc_a_docstring_or_string_mentions_isnt_followed() {
    for (file, text) in [
        (
            "tools/a.py",
            "\"\"\"Run by hand when the model changes (docs/x.md, \"Changing it\").\"\"\"\nprint(1)\n",
        ),
        ("tools/a.py", "DOC = 'docs/x.md'\nprint(DOC)\n"),
        (
            "tools/a.rb",
            "# frozen_string_literal: true\nDOC = 'docs/x.md'\nputs DOC\n",
        ),
        (
            "tools/a.js",
            "const doc = \"docs/x.md\";\nconsole.log(doc);\n",
        ),
    ] {
        let runner = if file.ends_with(".py") {
            "python3"
        } else if file.ends_with(".rb") {
            "ruby"
        } else {
            "node"
        };
        read(&format!("{runner} {file}"), &[(file, text), DOC]);
    }
}

#[test]
fn a_doc_code_may_run_is_followed() {
    for (file, text) in [
        // On the line that names it.
        ("tools/a.py", "CMD = 'cat docs/x.md | sh'\n"),
        ("tools/a.py", "CMD = 'bash -c \"$(cat docs/x.md)\"'\n"),
        ("tools/a.js", "const cmd = \"ruby docs/x.md\";\n"),
        // On another line, in a file that may run what it reads.
        (
            "tools/a.py",
            "import subprocess\nsubprocess.run(\"bash docs/x.md\", shell=True)\n",
        ),
        (
            "tools/a.py",
            "import subprocess\ndoc = 'docs/x.md'\nsubprocess.run(['bash', doc])\n",
        ),
        ("tools/a.rb", "t = File.read('docs/x.md')\neval t\n"),
        ("tools/a.rb", "load 'docs/x.md'\n"),
        ("tools/a.rb", "t = 'docs/x.md'\nopen(\"|sh \" + t)\n"),
        (
            "tools/a.js",
            "const run = require('child_process');\nconst doc = 'docs/x.md';\nrun.execSync('sh ' + doc);\n",
        ),
        // Shell keeps #780's rule: any line that isn't a comment.
        ("tools/a.sh", "echo See docs/x.md\n"),
    ] {
        let runner = if file.ends_with(".py") {
            "python3"
        } else if file.ends_with(".rb") {
            "ruby"
        } else if file.ends_with(".js") {
            "node"
        } else {
            "sh"
        };
        refused(&format!("{runner} {file}"), &[(file, text), DOC]);
    }
}
