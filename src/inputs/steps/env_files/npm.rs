//! Which of a `package.json`'s scripts a package manager runs (#816). The search (`scan.rs`)
//! used to follow every script whenever a text named `npm`, `pnpm`, `yarn` or `bun`. Most
//! commands run none of them (`pnpm exec eslint`) or one and its hooks (`pnpm run build`), and
//! the other scripts may lead far from anything the step runs.
//!
//! [`select`] reads each invocation in a text. What it can't place reads every script, as
//! before: a subcommand not on the list, a script name that isn't plain text, a filter
//! (`--filter`, `--workspace`), or a manager named with nothing after it. A run in every
//! workspace (`pnpm -r run setup`, `npm run setup --workspaces`, `yarn workspaces foreach -A run
//! setup`) selects its script like a plain run: each member's `package.json` is read with it
//! (#570).
//! [`narrowed`] then holds only the selected scripts in a `package.json`, adding each script a
//! selected one runs by name (`pnpm run setup`, `run-s a b`, `concurrently "npm:a"`). Every
//! key outside `scripts` stays followed. The workspace's member packages (`members`) are read
//! with the same selection, since `install` runs their lifecycle scripts and `exec` may run
//! their `bin`, and the managers' own settings, which may run code on any command (`CONFIG`),
//! are followed whole.

use globset::{GlobBuilder, GlobSetBuilder};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// Programs that run a package's scripts or binaries.
pub(super) const MANAGERS: &[&str] = &["npm", "pnpm", "yarn", "bun"];

/// Programs that run a package binary and no script.
pub(super) const EXECUTORS: &[&str] = &["npx", "pnpx", "bunx"];

/// Settings files a package manager reads on any command, which may run a project file
/// (`.pnpmfile.cjs`, `.yarnrc.yml`'s `yarnPath` and `plugins`, `.npmrc`'s `node-options` and
/// `script-shell`, `pnpm-workspace.yaml`'s `pnpmfile`).
pub(super) const CONFIG: &[&str] = &[
    ".npmrc",
    ".pnpmfile.cjs",
    ".yarnrc.yml",
    ".yarnrc",
    "pnpm-workspace.yaml",
];

/// Options known to change nothing about which package's scripts run. Any other reads every script.
const PLAIN_FLAGS: &[&str] = &[
    "--silent",
    "-s",
    "--quiet",
    "-q",
    "--verbose",
    "--if-present",
    "--frozen-lockfile",
    "--prefer-frozen-lockfile",
    "--immutable",
    "--prefer-offline",
    "--offline",
    "--prod",
    "--production",
    "-P",
    "--dev",
    "-D",
    "--ignore-scripts",
    "--force",
    "--save-dev",
    "--save-exact",
    "-E",
    "--strict-peer-dependencies",
    "--check-files",
];

/// A manager's options that run a command in every workspace member, whose `package.json` files
/// are read anyway (`members`). bun's `-r` is `--preload`, so none are bun's.
fn recursive_flags(manager: &str) -> &'static [&'static str] {
    match manager {
        "pnpm" => &["-r", "--recursive"],
        "npm" => &["--workspaces", "-ws", "--include-workspace-root"],
        _ => &[],
    }
}

/// `yarn workspaces foreach`'s options: which members run, and how (`-A`, `--parallel`). Each
/// runs only members' scripts, and every member's `package.json` is read.
const FOREACH_FLAGS: &[&str] = &[
    "-A",
    "--all",
    "-R",
    "--recursive",
    "-W",
    "--worktree",
    "-p",
    "--parallel",
    "-v",
    "--verbose",
    "-i",
    "--interlaced",
    "-t",
    "--topological",
    "--topological-dev",
];

/// Of the options known to change nothing about which package runs, the ones whose value is
/// the next word unless it's given with `=` (`--reporter silent`).
const PLAIN_VALUED: &[&str] = &[
    "--reporter",
    "--loglevel",
    "--network-concurrency",
    "--child-concurrency",
];

/// The index of `words`' first word that isn't an option or an option's value, `None` when an
/// option may change which package's scripts run. Only an option named exactly in
/// [`PLAIN_FLAGS`] or [`PLAIN_VALUED`], or a `--no-` one, passes: any other, an abbreviation
/// npm expands (`--pref` for `--prefix`) and a `--` among them read every script. With `all`,
/// every option up to a `--` is checked, past the positional words too.
fn past_options(words: &[&str], all: bool) -> Option<usize> {
    past_options_with(words, all, &[])
}

/// [`past_options`], with `extra` flags passing too.
fn past_options_with(words: &[&str], all: bool, extra: &[&str]) -> Option<usize> {
    let mut first = None;
    let mut at = 0;
    while let Some(word) = words.get(at) {
        if *word == "--" {
            // A `--` before any positional word ends the options too early to place the command.
            first?;
            break;
        }
        if !word.starts_with('-') || *word == "-" {
            first.get_or_insert(at);
            if !all {
                break;
            }
            at += 1;
            continue;
        }
        let (name, inline) = word
            .split_once('=')
            .map_or((*word, false), |(name, _)| (name, true));
        at += match name {
            name if PLAIN_VALUED.contains(&name) && !inline => 2,
            name if PLAIN_VALUED.contains(&name) => 1,
            name if !inline
                && (PLAIN_FLAGS.contains(&name)
                    || extra.contains(&name)
                    || name.starts_with("--no-")) =>
            {
                1
            }
            _ => return None,
        };
    }
    Some(first.unwrap_or(words.len()))
}

/// The scripts each lifecycle subcommand runs.
const INSTALL: &[&str] = &[
    "pnpm:devPreinstall",
    "preinstall",
    "install",
    "postinstall",
    "prepublish",
    "preprepare",
    "prepare",
    "postprepare",
    "dependencies",
];
const PUBLISH: &[&str] = &[
    "prepublishOnly",
    "prepublish",
    "prepack",
    "prepare",
    "postpack",
    "publish",
    "postpublish",
];

/// What the invocations of a text run: `None` for every script.
pub(super) type Selection = Option<BTreeSet<String>>;

/// What a `package.json` read with a selection is held under: its path, this, and the
/// selected names. No path holds a NUL.
const SELECTED: &str = "\0scripts=";

/// `path`, a `package.json`, marked with the scripts `selection` holds (as it stands for every
/// script).
pub(super) fn with_selection(path: String, selection: &Selection) -> String {
    match selection {
        None => path,
        Some(names) => {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            format!("{path}{SELECTED}{}", names.join("\u{1f}"))
        }
    }
}

/// A file as the search holds it: its path, and the scripts selected when it's a
/// `package.json` read with a selection (`with_selection`).
pub(super) fn split(file: &str) -> (&str, Option<BTreeSet<String>>) {
    match file.split_once(SELECTED) {
        None => (file, None),
        Some((path, names)) => (
            path,
            Some(
                names
                    .split('\u{1f}')
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
                    .collect(),
            ),
        ),
    }
}

/// The scripts the package-manager invocations in `text` run (`None`: every script).
/// Its lines are shell commands, read as the step's own text is ([`syntax`]).
pub(super) fn select(text: &str) -> Selection {
    select_as(text, syntax(None, text))
}

/// How a file marks a comment line, for [`select`]: a line that only says what a command does
/// (`# pnpm downloads the store here` in an `.npmrc`) runs nothing. Failing closed, a line is
/// a comment only where its file's language comments with that marker, and never when it
/// holds `{`, `$`, a backquote or `%`: Ruby's `#{…}`, a template literal's `${…}`, a Python
/// f-string's `{…}` and Make's `$(shell …)` run code on such a line.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Syntax {
    /// No line is a comment: a language cigen doesn't place, or a string that spans lines.
    Plain,
    /// `#`: a shell, Ruby, YAML, TOML, Make.
    Hash,
    /// `#` or `;`: an `.npmrc` or `.yarnrc`, which are INI.
    Ini,
    /// `//`: JavaScript and TypeScript.
    Slash,
}

/// The [`Syntax`] of `text`, the file at `file` (`None`: the step's own shell text). A string
/// may span lines in a Python file holding a triple quote, a JavaScript one holding a
/// backquote, and a `#` language's file that [`spans_lines`]. A `#` or `//` line inside one is
/// text a command can run (`sh` runs `// x; pnpm run setup`'s second command), so no line of
/// such a file is a comment.
pub(super) fn syntax(file: Option<&str>, text: &str) -> Syntax {
    const HASH_NAMES: [&str; 9] = [
        "Makefile",
        "makefile",
        "GNUmakefile",
        "Dockerfile",
        "Rakefile",
        "Gemfile",
        "Brewfile",
        "justfile",
        "Justfile",
    ];
    const HASH_EXTENSIONS: [&str; 14] = [
        "sh", "bash", "zsh", "ksh", "rb", "rake", "gemspec", "yml", "yaml", "toml", "mk", "env",
        "cfg", "conf",
    ];
    const JAVASCRIPT: [&str; 8] = ["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx"];
    let hash = match spans_lines(text) {
        true => Syntax::Plain,
        false => Syntax::Hash,
    };
    let Some(file) = file else {
        return hash;
    };
    let name = file.rsplit('/').next().unwrap_or(file);
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    let first = text.lines().next().unwrap_or("");
    let shebang = |interpreters: &[&str]| {
        extension.is_none()
            && first.starts_with("#!")
            && interpreters
                .iter()
                .any(|interpreter| first.contains(interpreter))
    };
    if extension == Some("py") || shebang(&["python"]) {
        return match text.contains("\"\"\"") || text.contains("'''") {
            true => Syntax::Plain,
            false => Syntax::Hash,
        };
    }
    if extension.is_some_and(|extension| JAVASCRIPT.contains(&extension))
        || shebang(&["node", "deno", "bun"])
    {
        return match text.contains('`') {
            true => Syntax::Plain,
            false => Syntax::Slash,
        };
    }
    if matches!(name, ".npmrc" | ".yarnrc") || extension == Some("ini") {
        return Syntax::Ini;
    }
    if HASH_NAMES.contains(&name)
        || extension.is_some_and(|extension| HASH_EXTENSIONS.contains(&extension))
        || shebang(&["sh", "ruby"])
    {
        return hash;
    }
    Syntax::Plain
}

/// Whether `text` may hold a string over several lines, where a `#` line is text a command may
/// run (`node -e "…\n# …"`): a line whose quotes don't pair up (Ruby's and a shell's `"…"` and
/// `'…'` span lines), a here-doc (`<<~SH`) or Ruby's `%q(…)`, `%Q(…)` and `%(…)`. An apostrophe
/// in a comment counts too, failing closed.
fn spans_lines(text: &str) -> bool {
    text.contains("<<")
        || ["%q", "%Q", "%("]
            .iter()
            .any(|literal| text.contains(literal))
        || text.lines().any(|line| {
            let line = line
                .replace("\\\\", "")
                .replace("\\\"", "")
                .replace("\\'", "");
            line.matches('"').count() % 2 == 1 || line.matches('\'').count() % 2 == 1
        })
}

/// Whether `line` is a comment in `syntax` (see [`Syntax`]).
fn comment(line: &str, syntax: Syntax) -> bool {
    let line = line.trim_start();
    let marked = match syntax {
        Syntax::Plain => false,
        Syntax::Hash => line.starts_with('#'),
        Syntax::Ini => line.starts_with('#') || line.starts_with(';'),
        Syntax::Slash => line.starts_with("//"),
    };
    marked && !line.contains(['{', '$', '`', '%'])
}

/// [`select`] for a text in `syntax`.
pub(super) fn select_as(text: &str, syntax: Syntax) -> Selection {
    let mut scripts = BTreeSet::new();
    let commands = text.lines().filter(|line| !comment(line, syntax));
    for segment in commands.flat_map(|line| line.split([';', '&', '|'])) {
        let words: Vec<&str> = segment
            .split(|c: char| c.is_whitespace() || "\"'`(),{}[]<>".contains(c))
            .filter(|word| !word.is_empty())
            .collect();
        for (at, word) in words.iter().enumerate() {
            let program = word.rsplit('/').next().unwrap_or(word);
            if let Some(name) = script_reference(word) {
                scripts.extend(with_hooks(name?));
                continue;
            }
            if EXECUTORS.contains(&program) {
                continue;
            }
            if MANAGERS.contains(&program) {
                scripts.extend(invocation(program, &words[at + 1..])?);
            } else if let Some(more) = script_runner(program, &words[at + 1..]) {
                scripts.extend(more?);
            }
        }
    }
    Some(scripts)
}

/// [`select`] for a file's text: in JSON (a `package.json`, a tool's settings), each string
/// value is read as a command on its own, since keys and structure run nothing
/// (`"engines": {"pnpm": ">=9"}`), while a value may (lint-staged's `"*.js": "pnpm run
/// setup"`). Any other text is read as it stands.
pub(super) fn select_in(text: &str, syntax: Syntax) -> Selection {
    let Ok(json) = serde_json::from_str::<Value>(text) else {
        return select_as(text, syntax);
    };
    let mut scripts = BTreeSet::new();
    let mut pending = vec![&json];
    while let Some(value) = pending.pop() {
        match value {
            Value::String(command) => scripts.extend(select(command)?),
            Value::Array(values) => pending.extend(values),
            Value::Object(values) => pending.extend(values.values()),
            _ => {}
        }
    }
    Some(scripts)
}

/// `concurrently`'s `npm:build` (and `pnpm:`, `yarn:`, `bun:`): the script `build`, or `None`
/// in the result for a pattern.
fn script_reference(word: &str) -> Option<Option<&str>> {
    let (manager, name) = word.split_once(':')?;
    MANAGERS.contains(&manager).then(|| plain(name))
}

/// The scripts one invocation runs, `None` for every one. `words` follow the manager.
fn invocation(manager: &str, words: &[&str]) -> Selection {
    // npm reads its own options anywhere before a `--`, so every one is checked there.
    let npm = manager == "npm";
    let recursive = recursive_flags(manager);
    let start = past_options_with(words, npm, recursive)?;
    let mut subcommand = *words.get(start)?;
    let mut after = &words[start + 1..];
    // `yarn workspaces foreach [options] run <script>`: the script runs in each member.
    if manager == "yarn" && subcommand == "workspaces" && after.first() == Some(&"foreach") {
        let rest = &after[1..];
        let at = past_options_with(rest, false, FOREACH_FLAGS)?;
        subcommand = *rest.get(at)?;
        if subcommand != "run" {
            return None;
        }
        after = &rest[at + 1..];
    }
    let mut scripts = BTreeSet::new();
    match subcommand {
        // The words after the program are its own (`pnpm exec tsc --noEmit`).
        "exec" | "x" | "dlx" => {
            past_options(after, false)?;
        }
        // And those after the script's name are the script's, but for npm.
        "run" | "run-script" | "rum" | "urn" => {
            let name = *after.get(past_options_with(after, false, recursive)?)?;
            scripts.extend(with_hooks(plain(name)?));
        }
        _ if !npm && past_options(after, true).is_none() => return None,
        _ => {}
    }
    match subcommand {
        "exec" | "x" | "dlx" | "run" | "run-script" | "rum" | "urn" => {}
        "test" | "t" | "tst" | "start" | "stop" if manager != "bun" => {
            let name = match subcommand {
                "t" | "tst" => "test",
                name => name,
            };
            scripts.extend(with_hooks(name));
        }
        "restart" if manager != "bun" => {
            for name in ["restart", "stop", "start"] {
                scripts.extend(with_hooks(name));
            }
        }
        "install" | "i" | "ci" | "add" | "rebuild" | "rb" | "update" | "up" | "upgrade"
        | "remove" | "rm" | "uninstall" | "un" | "link" | "unlink" | "prune" | "dedupe"
        | "import" | "fetch" => scripts.extend(INSTALL.iter().map(|name| name.to_string())),
        "install-test" | "it" => {
            scripts.extend(INSTALL.iter().map(|name| name.to_string()));
            scripts.extend(with_hooks("test"));
        }
        "pack" | "publish" => scripts.extend(PUBLISH.iter().map(|name| name.to_string())),
        "version" => scripts.extend(with_hooks("version")),
        _ => return None,
    }
    Some(scripts)
}

/// The scripts a script runner (`run-s`, `run-p`, `npm-run-all`) names, `None` in the result
/// for a pattern or a runner cigen doesn't read (`turbo`, `nx`, `lerna`, `wireit`, `node
/// --run`). `None` when `program` runs no script.
fn script_runner(program: &str, words: &[&str]) -> Option<Selection> {
    match program {
        "run-s" | "run-p" | "npm-run-all" | "npm-run-all2" => {
            let mut scripts = BTreeSet::new();
            for word in words.iter().filter(|word| !word.starts_with('-')) {
                let Some(name) = plain(word) else {
                    return Some(None);
                };
                scripts.extend(with_hooks(name));
            }
            Some(Some(scripts))
        }
        "turbo" | "nx" | "lerna" | "wireit" | "ultra" | "corepack" => Some(None),
        "node" if words.iter().any(|word| word.starts_with("--run")) => Some(None),
        _ => None,
    }
}

/// `name` when it's a script's plain name: no variable, pattern or template.
fn plain(name: &str) -> Option<&str> {
    (!name.is_empty() && !name.contains(['$', '*', '?', '{', '}', '[', ']', '%', '\\']))
        .then_some(name)
}

/// `name` with the scripts npm runs around it.
fn with_hooks(name: &str) -> [String; 3] {
    [
        name.to_string(),
        format!("pre{name}"),
        format!("post{name}"),
    ]
}

/// `text`, a `package.json`, with only `selected` of its scripts and those they run by name.
/// `None` when it should be read whole: it isn't a JSON object, a dependency is a project folder
/// (`file:`, `link:`, `portal:`, whose install runs that package's scripts), or a selected
/// script runs one cigen can't name.
pub(super) fn narrowed(text: &str, selected: &BTreeSet<String>) -> Option<String> {
    let Value::Object(mut json) = serde_json::from_str::<Value>(text).ok()? else {
        return None;
    };
    let local = |deps: &Value| {
        deps.as_object().is_some_and(|deps| {
            deps.values().any(|spec| {
                spec.as_str().is_some_and(|spec| {
                    ["file:", "link:", "portal:"]
                        .iter()
                        .any(|prefix| spec.starts_with(prefix))
                })
            })
        })
    };
    let dependency_maps = [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
    ];
    if dependency_maps
        .iter()
        .filter_map(|key| json.get(*key))
        .any(local)
    {
        return None;
    }
    let scripts = match json.remove("scripts") {
        None => return Some(Value::Object(json).to_string()),
        Some(Value::Object(scripts)) => scripts,
        Some(_) => return None,
    };
    let mut kept = BTreeSet::new();
    let mut pending: Vec<String> = selected.iter().cloned().collect();
    while let Some(name) = pending.pop() {
        if !kept.insert(name.clone()) {
            continue;
        }
        let Some(script) = scripts.get(&name) else {
            continue;
        };
        let text = script.as_str()?;
        pending.extend(select(text)?);
    }
    let held: serde_json::Map<String, Value> = (scripts.into_iter())
        .filter(|(name, _)| kept.contains(name))
        .collect();
    json.insert("scripts".to_string(), Value::Object(held));
    Some(Value::Object(json).to_string())
}

/// The `package.json` of each workspace member of the workspace `dir` is in (relative to the
/// project root): from `dir`'s `package.json` `workspaces` and its `pnpm-workspace.yaml`
/// `packages`, and those of each directory above it. A glob cigen can't read takes every
/// `package.json` under that workspace.
pub(super) fn members(root: &Path, dir: &str) -> Vec<String> {
    // Inside a snapshot, each directory's are listed once: every job that runs a script asks
    // again (#950).
    type Memo = std::collections::HashMap<(std::path::PathBuf, String), Vec<String>>;
    const NAME: &str = "npm::members";
    let key = (root.to_path_buf(), dir.to_string());
    let known = crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| memo.get(&key).cloned());
    if let Some(Some(known)) = known {
        return known;
    }
    let found = read_members(root, dir);
    crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| memo.insert(key, found.clone()));
    found
}

/// [`members`], read from the tree.
fn read_members(root: &Path, dir: &str) -> Vec<String> {
    let mut found = BTreeSet::new();
    let mut current = Some(dir.trim_matches('/').to_string());
    while let Some(here) = current {
        let globs = workspace_globs(root, &here);
        if !globs.is_empty() {
            found.extend(matching(root, &here, &globs));
        }
        current =
            (!here.is_empty()).then(|| here.rsplit_once('/').map_or("", |(up, _)| up).to_string());
    }
    found.into_iter().collect()
}

fn joined(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

fn workspace_globs(root: &Path, dir: &str) -> Vec<String> {
    let read = |name: &str| {
        crate::tree::read_to_string(root, Path::new(&joined(dir, name)))
            .ok()
            .flatten()
    };
    let mut globs = Vec::new();
    if let Some(json) =
        read("package.json").and_then(|text| serde_json::from_str::<Value>(&text).ok())
    {
        let listed = json
            .get("workspaces")
            .map(|value| value.get("packages").unwrap_or(value));
        globs.extend(
            (listed.and_then(Value::as_array).into_iter().flatten())
                .filter_map(|glob| glob.as_str().map(str::to_string)),
        );
    }
    if let Some(yaml) = read("pnpm-workspace.yaml")
        .and_then(|text| serde_yaml::from_str::<serde_yaml::Value>(&text).ok())
    {
        let listed = yaml
            .get("packages")
            .and_then(serde_yaml::Value::as_sequence);
        globs.extend(
            (listed.into_iter().flatten()).filter_map(|glob| glob.as_str().map(str::to_string)),
        );
    }
    globs
}

/// The `package.json` files under `dir` whose folders `globs` match (exclusions are ignored:
/// reading more only adds). Every one under `dir` when a glob can't be read.
fn matching(root: &Path, dir: &str, globs: &[String]) -> Vec<String> {
    let mut set = GlobSetBuilder::new();
    let mut any = false;
    for glob in globs.iter().filter(|glob| !glob.starts_with('!')) {
        let glob = glob.trim_start_matches("./").trim_end_matches('/');
        match GlobBuilder::new(glob).literal_separator(true).build() {
            Ok(glob) => {
                set.add(glob);
            }
            Err(_) => any = true,
        }
    }
    let set = set.build().ok();
    let under = crate::tree::files_under(root, Path::new(dir)).unwrap_or_default();
    (under.iter())
        .map(|path| crate::pathspec::slash(path))
        .filter(|path| path.ends_with("/package.json"))
        .filter(|path| {
            let folder = path.trim_end_matches("/package.json");
            let relative = if dir.is_empty() {
                folder
            } else {
                folder.strip_prefix(&format!("{dir}/")).unwrap_or(folder)
            };
            any || set.as_ref().is_none_or(|set| set.is_match(relative))
        })
        .filter(|path| !path.split('/').any(|part| part == "node_modules"))
        .collect()
}

#[cfg(test)]
mod tests {
    /// A snapshot remembers a workspace's members only while it lives: the next run, with a
    /// member added, lists it (#950).
    #[test]
    fn the_next_run_sees_a_new_workspace_member() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("package.json", r#"{"workspaces": ["packages/*"]}"#);
        write("packages/one/package.json", "{}");
        let first = {
            let _snapshot = crate::pathspec::Snapshot::begin();
            let first = super::members(root, "");
            assert_eq!(super::members(root, ""), first);
            first
        };
        assert_eq!(first, vec!["packages/one/package.json".to_string()]);
        write("packages/two/package.json", "{}");
        let second = {
            let _snapshot = crate::pathspec::Snapshot::begin();
            super::members(root, "")
        };
        assert_eq!(
            second,
            vec![
                "packages/one/package.json".to_string(),
                "packages/two/package.json".to_string()
            ]
        );
    }

    use super::{Syntax, narrowed, select, select_as, select_in, syntax};
    use std::collections::BTreeSet;

    fn names(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn each_command_runs_its_scripts() {
        for (text, scripts) in [
            ("pnpm exec eslint .", vec![]),
            ("pnpm exec tsc --noEmit -p client", vec![]),
            ("npx tsc -p client", vec![]),
            (
                "pnpm --reporter silent run setup",
                vec!["setup", "presetup", "postsetup"],
            ),
            (
                "pnpm --reporter=silent run setup",
                vec!["setup", "presetup", "postsetup"],
            ),
            (
                "pnpm run setup --pref x",
                vec!["setup", "presetup", "postsetup"],
            ),
            ("pnpm dlx cowsay hi && yarn exec jest", vec![]),
            ("pnpm run lint", vec!["lint", "prelint", "postlint"]),
            (
                "npm run --silent build:test",
                vec!["build:test", "prebuild:test", "postbuild:test"],
            ),
            ("npm test", vec!["test", "pretest", "posttest"]),
            (
                "echo x; pnpm --silent run a | tee log",
                vec!["a", "prea", "posta"],
            ),
            (
                "system(\"pnpm\", \"run\", \"a\")",
                vec!["a", "prea", "posta"],
            ),
            (
                "run-s a b",
                vec!["a", "prea", "posta", "b", "preb", "postb"],
            ),
            (
                "concurrently \"npm:a\" \"tsc -w\"",
                vec!["a", "prea", "posta"],
            ),
            ("echo no manager here", vec![]),
            ("# pnpm will download them\nstore-dir=x", vec![]),
            // A run in every workspace member (#570).
            ("pnpm -r run setup", vec!["setup", "presetup", "postsetup"]),
            (
                "pnpm --recursive --silent run setup",
                vec!["setup", "presetup", "postsetup"],
            ),
            ("pnpm -r exec eslint", vec![]),
            (
                "npm run setup --workspaces",
                vec!["setup", "presetup", "postsetup"],
            ),
            (
                "npm -ws --include-workspace-root run setup",
                vec!["setup", "presetup", "postsetup"],
            ),
            (
                "yarn workspaces foreach -A --parallel run setup",
                vec!["setup", "presetup", "postsetup"],
            ),
        ] {
            assert_eq!(select(text), Some(names(&scripts)), "{text}");
        }
        assert!(select("pnpm install").unwrap().contains("postinstall"));
        assert!(
            select("pnpm install")
                .unwrap()
                .contains("pnpm:devPreinstall")
        );
        assert!(select("npm publish").unwrap().contains("prepack"));
    }

    #[test]
    fn a_comment_is_one_only_in_its_files_language() {
        let setup = Some(names(&["setup", "presetup", "postsetup"]));
        // Each file's own comments run nothing.
        for (file, text) in [
            (
                ".npmrc",
                "# pnpm will download them\n; pnpm stores them\nstore-dir=x",
            ),
            ("tools/x.sh", "# pnpm frobnicate first\necho hi"),
            (
                "tools/x.rb",
                "# pnpm frobnicate first\nputs \"hi\" # \"quoted\"",
            ),
            ("tools/x.py", "# pnpm frobnicate first\nprint(1)"),
            ("tools/x.js", "// pnpm frobnicate first\nconsole.log(1)"),
        ] {
            assert_eq!(
                select_as(text, syntax(Some(file), text)),
                Some(names(&[])),
                "{file}"
            );
        }
        // A line that may run is read, whatever starts it.
        for (file, text) in [
            // In a string over several lines, the comment marker is text.
            (
                "tools/x.py",
                "subprocess.run(\"\"\"\n# pnpm run setup\n\"\"\", shell=True)",
            ),
            ("tools/x.py", "s = '''\n# pnpm run setup\n'''\nos.system(s)"),
            ("tools/x.js", "execSync(`\n// x; pnpm run setup\n`)"),
            // Interpolation runs code on a comment-like line.
            ("tools/x.rb", "s = \"\n#{`pnpm run setup`}\n\""),
            ("tools/y.py", "# {os.system('pnpm run setup')}"),
            ("Makefile", "x:\n\t# $(shell pnpm run setup)"),
            // A Ruby or shell string over several lines, or a here-doc.
            (
                "tools/x.rb",
                "cmd = \"set -e\n# x; pnpm run setup\n\"\nsystem(cmd)",
            ),
            ("tools/x.rb", "cmd = %q(\n# x; pnpm run setup\n)"),
            ("tools/x.sh", "node <<'JS'\n# x; pnpm run setup\nJS"),
            ("tools/x.sh", "node -e 'x\n# y; pnpm run setup\n'"),
            // `//` isn't a comment in a shell, nor `#` in a language cigen doesn't place.
            ("tools/x.sh", "// x; pnpm run setup"),
            ("tools/x.lua", "# x; pnpm run setup"),
            ("tools/x.js", "# x; pnpm run setup"),
        ] {
            assert_eq!(
                select_as(text, syntax(Some(file), text)),
                setup,
                "{file}: {text}"
            );
        }
        assert_eq!(syntax(None, ""), Syntax::Hash);
        assert_eq!(
            syntax(None, "node <<'JS'\n# x; pnpm run setup\nJS"),
            Syntax::Plain
        );
        assert_eq!(
            syntax(Some("bin/x"), "#!/usr/bin/env node\n"),
            Syntax::Slash
        );
        assert_eq!(
            syntax(Some("bin/x"), "#!/usr/bin/env python3\n"),
            Syntax::Hash
        );
        assert_eq!(syntax(Some("bin/x"), "plain"), Syntax::Plain);
    }

    #[test]
    fn in_json_only_a_value_is_a_command() {
        let json = r#"{"engines":{"pnpm":">=9"},"packageManager":"pnpm@9.1.0","lint-staged":{"*.js":"pnpm run setup"}}"#;
        assert_eq!(
            select_in(json, Syntax::Plain),
            Some(names(&["setup", "presetup", "postsetup"]))
        );
        assert_eq!(select_in(r#"{"a":"pnpm frobnicate"}"#, Syntax::Plain), None);
        assert_eq!(select_in("pnpm : x", Syntax::Plain), None);
    }

    #[test]
    fn what_it_cant_place_runs_every_script() {
        for text in [
            "pnpm",
            "Install it with pnpm",
            "pnpm eslint",
            "yarn build",
            "pnpm run",
            "pnpm run \"$TASK\"",
            "pnpm --filter web run build",
            // bun's `-r` is `--preload`; a foreach that runs a command, or with a filter.
            "bun -r ./x.ts run build",
            "yarn -r run build",
            "npm -r run build",
            "yarn workspaces foreach -A build",
            "yarn workspaces foreach --include web run build",
            "yarn workspaces list",
            "pnpm -C client run build",
            "npm run build:*",
            "run-s build:*",
            "concurrently \"npm:build:*\"",
            "turbo run build",
            "nx run app:build",
            "lerna run build",
            "node --run build",
            "bun test",
            "pnpm frobnicate",
            "x=1 # then pnpm frobnicate",
            // An option cigen doesn't know may pick the package: an abbreviation npm expands
            // (`--pref`, `--works`), a new one, or npm's own after the script's name.
            "npm --pref tools run setup",
            "npm --works run setup",
            "npm run setup --pref tools",
            "pnpm --frobnicate run setup",
            "pnpm install --pref tools",
            "npm ci --prefix tools",
            "pnpm --reporter",
        ] {
            assert_eq!(select(text), None, "{text}");
        }
    }

    #[test]
    fn only_the_selected_scripts_and_those_they_name_are_held() {
        let json = r#"{"scripts":{"lint":"run-s a","a":"pnpm run b","b":"tsc","setup":"sh tools/w.sh"},"bin":"tools/cli.js"}"#;
        let held = narrowed(json, &names(&["lint"])).unwrap();
        assert!(
            held.contains("tsc") && held.contains("tools/cli.js"),
            "{held}"
        );
        assert!(!held.contains("tools/w.sh"), "{held}");
        assert!(!narrowed(json, &names(&[])).unwrap().contains("tools/w.sh"));
        for (json, selected) in [
            (r#"{"scripts":{"lint":"npm run \"$X\""}}"#, "lint"),
            (r#"{"scripts":{"lint":"turbo run x"}}"#, "lint"),
            (r#"{"scripts":{"lint":1}}"#, "lint"),
            (r#"{"scripts":"x"}"#, "lint"),
            (r#"{"dependencies":{"a":"file:./pkgs/a"}}"#, "lint"),
            (r#"{"devDependencies":{"a":"link:../a"}}"#, "lint"),
            ("[]", "lint"),
        ] {
            assert_eq!(narrowed(json, &names(&[selected])), None, "{json}");
        }
    }
}
