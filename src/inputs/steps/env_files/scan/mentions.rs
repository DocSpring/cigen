//! Names a file only mentions (#793): the search reads a mentioned file's own text for an
//! environment file, but doesn't follow the names in it, as #780 does for a data file
//! (`data.rs`).
//!
//! - In a `package.json` or a `pnpm-workspace.yaml`, a file named only under a key whose values
//!   tools read as data (`sideEffects`, `files`, the dependency maps, `patchedDependencies`) is
//!   mentioned. Every other key is followed, a key cigen doesn't know included: `scripts`, `bin`,
//!   `main`, `pnpmfile` and tool settings such as `jest.setupFiles` run code.
//! - In a Python, Ruby, JavaScript or stylesheet file, a data file named on a line that holds
//!   no word that may run it (`sh`, `bash`, `source`, `.`, `eval`, `python`, `node`, `runme` and
//!   the like) is mentioned: a docstring or a string. A file that may run text or a file it
//!   reads on another line (`eval`, `exec`, `system`, `subprocess`, `load`, `exec_module`, Ruby's
//!   backquotes) gets #780's rule instead: every non-comment line runs what it names. So does
//!   any other file, since shell, YAML, JSON and Markdown itself may hold shell.

use serde_json::Value;

/// `package.json` keys whose values npm, pnpm, yarn, bundlers and test runners read as data,
/// never as a file to run.
const DATA_KEYS: &[&str] = &[
    "sideEffects",
    "files",
    "cacheDirectories",
    "browserslist",
    "types",
    "typings",
    "repository",
    "homepage",
    "bugs",
    "funding",
    "keywords",
    "engines",
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "peerDependenciesMeta",
    "optionalDependencies",
    "bundleDependencies",
    "bundledDependencies",
    "overrides",
    "resolutions",
];

/// A `package.json`'s text split in two: its data keys' values (and `pnpm.overrides`), and the
/// rest. `None` when it isn't a JSON object.
pub(super) fn npm_data(text: &str) -> Option<(String, String)> {
    let Value::Object(mut rest) = serde_json::from_str::<Value>(text).ok()? else {
        return None;
    };
    let mut data: Vec<Value> = DATA_KEYS
        .iter()
        .filter_map(|key| rest.remove(*key))
        .collect();
    if let Some(Value::Object(pnpm)) = rest.get_mut("pnpm")
        && let Some(overrides) = pnpm.remove("overrides")
    {
        data.push(overrides);
    }
    Some((
        Value::Array(data).to_string(),
        Value::Object(rest).to_string(),
    ))
}

/// `pnpm-workspace.yaml` keys whose values pnpm reads as data, never as a file to run: package
/// globs, version catalogs, dependency rules and patch files. Every other key is followed, one
/// cigen doesn't know included: `pnpmfile`, `tasks` and `scriptShell` run code.
const WORKSPACE_DATA_KEYS: &[&str] = &[
    "packages",
    "catalog",
    "catalogs",
    "overrides",
    "packageExtensions",
    "peerDependencyRules",
    "patchedDependencies",
    "allowedDeprecatedVersions",
    "supportedArchitectures",
    "minimumReleaseAgeExclude",
    "ignoredOptionalDependencies",
    "allowBuilds",
    "onlyBuiltDependencies",
    "neverBuiltDependencies",
    "ignoredBuiltDependencies",
];

/// A `pnpm-workspace.yaml`'s text split in two, as [`npm_data`] splits a `package.json`: its
/// data keys' values, and the rest. `None` when it isn't a YAML mapping.
pub(super) fn workspace_data(text: &str) -> Option<(String, String)> {
    let serde_yaml::Value::Mapping(mut rest) = serde_yaml::from_str(text).ok()? else {
        return None;
    };
    let data: Vec<serde_yaml::Value> = WORKSPACE_DATA_KEYS
        .iter()
        .filter_map(|key| rest.remove(*key))
        .collect();
    Some((
        serde_yaml::to_string(&data).ok()?,
        serde_yaml::to_string(&rest).ok()?,
    ))
}

/// Extensions of files in a language a Markdown file's name in a string or a docstring doesn't
/// run: Python, Ruby, JavaScript and TypeScript, and stylesheets.
const CODE: &[&str] = &[
    ".py", ".rb", ".rake", ".gemspec", ".js", ".mjs", ".cjs", ".jsx", ".ts", ".mts", ".cts",
    ".tsx", ".css", ".scss", ".sass", ".less",
];

/// Whether a Markdown file `relative`'s `text` names is mentioned on any line that holds no word
/// that may run it (`runs_on_line`): a file in one of the `CODE` languages that runs nothing it
/// reads (`runs_text`).
pub(super) fn code(relative: &str, text: &str) -> bool {
    CODE.iter().any(|ext| relative.ends_with(ext)) && !runs_text(relative, text)
}

/// Parts of a call that runs text, a command or a file by a path a value holds, matched
/// anywhere in the text: a spelling this misses (`builtins.eval`) still holds one, failing closed.
const RUNS: &[&str] = &[
    "eval",
    "exec",
    "runpy",
    "getoutput",
    "getstatusoutput",
    // Ruby's pipe open: `open("|" + cmd)`, `IO.read("|…")` run a command.
    "\"|",
    "'|",
    "SourceFileLoader",
    "subprocess",
    "popen",
    "Popen",
    "spawn",
    "child_process",
    "Function(",
    "vm.",
    "Open3",
    "%x",
    "Kernel.",
    "shelljs",
    "zx",
];

/// Words that run what follows them, matched where a word starts (`system(c)`, `os.system`,
/// `load p`, `Kernel.load`) and not inside one (`filesystem`, `download`).
const RUN_CALLS: &[&str] = &["system", "load"];

/// Whether `text` may run text or a file it holds by a value, which a line naming the file
/// needn't show (`t = File.read("docs/x.md")`, then `eval t`).
fn runs_text(relative: &str, text: &str) -> bool {
    let ruby = [".rb", ".rake", ".gemspec"]
        .iter()
        .any(|ext| relative.ends_with(ext));
    if ruby && text.contains('`') {
        return true;
    }
    RUNS.iter().any(|part| text.contains(part))
        || RUN_CALLS.iter().any(|call| {
            text.match_indices(call).any(|(at, _)| {
                let before = text[..at].chars().next_back();
                let after = text[at + call.len()..].chars().next();
                !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                    && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
            })
        })
}

/// Words that may run a file named on the same line: shells and `source`, interpreters, and
/// programs that run a Markdown file's code.
const RUNNERS: &[&str] = &[
    "sh", "bash", "zsh", "dash", "ksh", "fish", "source", "exec", "eval", "system", "load",
    "require", "spawn", "popen", "python", "ruby", "node", "nodejs", "deno", "bun", "perl", "php",
    "runme", "mdsh",
];

/// Whether `line` holds a word that may run a file it names (`"bash docs/x.md"`, `cat docs/x.md
/// | sh`, `python3 README.md`).
pub(super) fn runs_on_line(line: &str) -> bool {
    dot_command(line)
        || (line.split(|c: char| c.is_whitespace() || "\"'`(),;[]{}|&<>=:$".contains(c)))
            .map(|word| word.rsplit('/').next().unwrap_or(word))
            .any(|word| {
                let interpreter = word.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
                RUNNERS.contains(&word)
                    || (!interpreter.is_empty() && RUNNERS.contains(&interpreter))
            })
}

/// Whether `line` holds `.` as a command (`. docs/x.md`, `"cd a; . x.md"`): at the start or
/// after a blank, a quote or a shell separator, with a blank after it. A full stop ends a word
/// or a bracket (`(README.md).`), so it isn't one.
fn dot_command(line: &str) -> bool {
    line.match_indices(". ").any(|(at, _)| {
        line[..at]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || "\"'`;&|(".contains(c))
    })
}

#[cfg(test)]
mod tests {
    use super::{code, npm_data, runs_on_line};

    #[test]
    fn only_data_keys_are_data() {
        let (data, rest) = npm_data(
            r#"{"scripts":{"b":"node x.js"},"sideEffects":["src/a.js"],"foo":["src/c.js"],
               "pnpm":{"overrides":{"x":"link:./v"},"patchedDependencies":{"y":"patches/y.patch"}}}"#,
        )
        .unwrap();
        assert!(
            data.contains("src/a.js") && data.contains("link:./v"),
            "{data}"
        );
        for followed in ["x.js", "src/c.js", "patches/y.patch"] {
            assert!(
                rest.contains(followed) && !data.contains(followed),
                "{followed}"
            );
        }
        assert_eq!(npm_data("[1]"), None);
        assert_eq!(npm_data("{"), None);
    }

    #[test]
    fn a_file_that_may_run_what_it_reads_is_no_code() {
        assert!(code(
            "tools/a.py",
            "\"\"\"See README.md.\"\"\"\nimport os\n"
        ));
        assert!(code("tools/a.py", "path = Path('downloads/filesystem')\n"));
        assert!(code("src/a.js", "// docs/x.md\nexport const a = 1\n"));
        for (file, text) in [
            ("tools/a.py", "exec(open(p).read())"),
            ("tools/a.py", "import subprocess"),
            ("tools/a.py", "spec.loader.exec_module(m)"),
            ("tools/a.py", "os.system(c)"),
            ("tools/a.py", "builtins.eval(t)"),
            ("tools/a.py", "network.eval()"),
            ("tools/a.py", "execfile(p)"),
            ("tools/a.py", "os.execv(p, [])"),
            ("lib/a.rb", "%x(cat p)"),
            ("lib/a.rb", "%x{cat p}"),
            ("lib/a.rb", "Kernel.load(p)"),
            ("lib/a.rb", "open(\"|sh \" + t)"),
            ("lib/a.rb", "IO.readlines('|' + c)"),
            ("tools/a.py", "commands.getstatusoutput(c)"),
            ("tools/a.py", "out = cmds.getoutput(c)"),
            (
                "src/a.js",
                "const cp = require('child_process'); cp.execSync(c)",
            ),
            (
                "src/a.js",
                "import { exec as run } from 'node:child_process'",
            ),
            ("src/a.js", "vm.runInContext(t, c)"),
            ("src/a.js", "new vm.Script(t)"),
            ("lib/a.rb", "t = File.read(p)\neval t"),
            ("lib/a.rb", "load p"),
            ("lib/a.rb", "x = `cat #{p}`"),
            ("lib/a.rb", "system(c)"),
            ("src/a.js", "require('child_process')"),
            ("src/a.js", "new Function(t)()"),
            ("src/a.js", "eval(t)"),
            ("tools/a.sh", "echo docs/x.md"),
            ("docs/x.md", "docs/y.md"),
            ("ci/a.yml", "run: docs/x.md"),
            ("package.json", "{}"),
        ] {
            assert!(!code(file, text), "{file}: {text}");
        }
    }

    #[test]
    fn a_line_runs_what_it_names_beside_a_runner() {
        for line in [
            "subprocess.run(\"bash README.md\")",
            "cat README.md | sh",
            "bash -c \"$(cat README.md)\"",
            ". docs/x.md",
            "os.system('cd a; . docs/x.md')",
            "CMD = '/usr/bin/python3.11 README.md'",
            "runme run --filename README.md",
        ] {
            assert!(runs_on_line(line), "{line}");
        }
        for line in [
            "Run by hand when the model changes (README.md, \"Changing the model\").",
            "const DOC = \"docs/x.md\"",
            "See docs/x.md.",
            "It ends here. Then docs/x.md",
            "(see docs/x.md). Next",
        ] {
            assert!(!runs_on_line(line), "{line}");
        }
    }
}
