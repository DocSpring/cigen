//! The commands a git hook runner's config runs, read as a step's are (#558 review): lefthook's
//! `run:`, `files:` and `runner:` values and its `templates:`, and a local pre-commit or prek
//! hook's `entry` with its `args`. A command with a glob, a loop or a computed name then makes
//! the job always run, as in a step. YAML merge keys (`<<: *base`) are applied first, as PyYAML
//! (pre-commit's loader) and lefthook apply them.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

/// lefthook's templates (`{staged_files}`, `{0}`, a `templates:` name): the files it passes,
/// which name none themselves, or a template's text, read on its own.
static TEMPLATE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\{[A-Za-z0-9_]+\}").expect("a valid regex"));

/// pre-commit languages whose `entry` isn't a command: a regex (`pygrep`), a message (`fail`).
const NOT_COMMANDS: &[&str] = &["pygrep", "fail"];

/// lefthook keys whose string values are commands: a command's `run`, the `files` command that
/// lists its files, a script's `runner`.
const LEFTHOOK_COMMANDS: &[&str] = &["run", "files", "runner"];

/// The most rounds of merge keys cigen applies (a merged mapping may hold one of its own).
const MOST_MERGES: usize = 8;

/// Config `name` parsed (TOML, or YAML and JSON with merge keys applied). `Err` says why cigen
/// can't read it.
pub(super) fn parsed(name: &str, text: &str) -> Result<Value, String> {
    if name.ends_with(".toml") {
        return toml::from_str(text).map_err(|_| "a TOML file cigen can't parse".to_string());
    }
    let mut yaml: serde_yaml::Value =
        serde_yaml::from_str(text).map_err(|_| "a file cigen can't parse".to_string())?;
    let mut rounds = 0;
    while has_merge(&yaml) {
        rounds += 1;
        if rounds > MOST_MERGES || yaml.apply_merge().is_err() {
            return Err("a YAML merge key cigen can't apply".into());
        }
    }
    serde_json::to_value(&yaml).map_err(|_| "a file cigen can't parse".to_string())
}

/// Whether `value` holds a `<<` key at any level.
fn has_merge(value: &serde_yaml::Value) -> bool {
    match value {
        serde_yaml::Value::Mapping(map) => map.contains_key("<<") || map.values().any(has_merge),
        serde_yaml::Value::Sequence(items) => items.iter().any(has_merge),
        serde_yaml::Value::Tagged(tagged) => has_merge(&tagged.value),
        _ => false,
    }
}

/// Whether `value` sets one of `keys` at any level (a key spelled through an alias, `? *k`,
/// included: the parse resolves it).
pub(super) fn sets_key(value: &Value, keys: &[&str]) -> bool {
    match value {
        Value::Object(map) => {
            map.keys().any(|key| keys.contains(&key.as_str()))
                || map.values().any(|item| sets_key(item, keys))
        }
        Value::Array(items) => items.iter().any(|item| sets_key(item, keys)),
        _ => false,
    }
}

/// The commands `runner`'s parsed config runs. `Err` says why cigen can't read them.
pub(super) fn commands(runner: &str, parsed: &Value) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    if runner == "lefthook" {
        lefthook_commands(parsed, false, &mut out);
        for command in &mut out {
            *command = TEMPLATE.replace_all(command, "").into_owned();
        }
        return Ok(out);
    }
    let repos = (parsed.get("repos").and_then(Value::as_array)).map_or(&[][..], Vec::as_slice);
    for repo in repos
        .iter()
        .filter(|repo| repo.get("repo") == Some(&"local".into()))
    {
        let hooks = (repo.get("hooks").and_then(Value::as_array)).map_or(&[][..], Vec::as_slice);
        for hook in hooks {
            let language = hook
                .get("language")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if NOT_COMMANDS.contains(&language) {
                continue;
            }
            let Some(entry) = hook.get("entry").and_then(Value::as_str) else {
                continue;
            };
            let args = (hook.get("args").and_then(Value::as_array)).map_or(&[][..], Vec::as_slice);
            let mut command = entry.to_string();
            for arg in args {
                match arg.as_str() {
                    Some(arg) => command.push_str(&format!(" '{}'", arg.replace('\'', "'\\''"))),
                    None => return Err("a hook argument that isn't a string".into()),
                }
            }
            out.push(command);
        }
    }
    Ok(out)
}

/// Each command string anywhere in `value`: a [`LEFTHOOK_COMMANDS`] key's, and every string
/// in the `templates` mapping (`in_templates`).
fn lefthook_commands(value: &Value, in_templates: bool, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                match item {
                    Value::String(command)
                        if in_templates || LEFTHOOK_COMMANDS.contains(&key.as_str()) =>
                    {
                        out.push(command.clone());
                    }
                    _ => lefthook_commands(item, in_templates || key == "templates", out),
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                lefthook_commands(item, in_templates, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{commands, parsed, sets_key};

    /// The commands config `name` of `runner` runs.
    fn read(runner: &str, name: &str, text: &str) -> Result<Vec<String>, String> {
        commands(runner, &parsed(name, text)?)
    }

    #[test]
    fn reads_lefthook_runs_and_local_entries() {
        let lefthook =
            "pre-commit:\n  commands:\n    lint:\n      run: sh tools/a.sh {staged_files}\n";
        assert_eq!(
            read("lefthook", "lefthook.yml", lefthook).unwrap(),
            ["sh tools/a.sh "]
        );
        let toml = "[pre-commit.commands.lint]\nrun = \"sh tools/b.sh\"\n";
        assert_eq!(
            read("lefthook", "lefthook.toml", toml).unwrap(),
            ["sh tools/b.sh"]
        );
        let pre_commit = "repos:\n- repo: local\n  hooks:\n  - id: a\n    entry: sh tools/a.sh\n    \
                          args: [--x, \"it's\"]\n    language: system\n  - id: b\n    entry: 'TODO'\n    \
                          language: pygrep\n- repo: https://github.com/pre-commit/pre-commit-hooks\n  \
                          hooks:\n  - id: c\n";
        assert_eq!(
            read("pre-commit", ".pre-commit-config.yaml", pre_commit).unwrap(),
            ["sh tools/a.sh '--x' 'it'\\''s'"]
        );
        assert!(read("lefthook", "lefthook.yml", "a: [").is_err());
    }

    /// #558 round 2: lefthook's `jobs:` list, `files:` command, script `runner:` and
    /// `templates:` are read.
    #[test]
    fn reads_every_lefthook_command() {
        let jobs = "pre-commit:\n  jobs:\n    - run: sh tools/a.sh\n    - name: b\n      run: sh tools/b.sh\n";
        assert_eq!(
            read("lefthook", "lefthook.yml", jobs).unwrap(),
            ["sh tools/a.sh", "sh tools/b.sh"]
        );
        let more = "templates:\n  wrap: sh tools/wrap.sh\npre-commit:\n  commands:\n    a:\n      \
                    files: sh tools/files.sh\n      run: '{wrap} lint'\n  scripts:\n    b.sh:\n      runner: sh tools/run.sh\n";
        let mut found = read("lefthook", "lefthook.yml", more).unwrap();
        found.sort();
        assert_eq!(
            found,
            [
                " lint",
                "sh tools/files.sh",
                "sh tools/run.sh",
                "sh tools/wrap.sh"
            ]
        );
    }

    /// #558 round 2: merge keys are applied, as PyYAML applies them, nested ones too, and a key
    /// spelled through an alias is a key.
    #[test]
    fn applies_merge_keys_and_aliases() {
        let entry = "base: &base\n  entry: sh tools/a.sh\n  language: system\nrepos:\n- repo: local\n  \
                     hooks:\n  - id: a\n    <<: *base\n";
        assert_eq!(
            read("pre-commit", ".pre-commit-config.yaml", entry).unwrap(),
            ["sh tools/a.sh"]
        );
        let local = "loc: &loc\n  repo: local\nrepos:\n- <<: *loc\n  hooks:\n  - id: a\n    entry: sh tools/b.sh\n";
        assert_eq!(
            read("pre-commit", ".pre-commit-config.yaml", local).unwrap(),
            ["sh tools/b.sh"]
        );
        let nested = "a: &a\n  entry: sh tools/c.sh\nb: &b\n  <<: *a\nrepos:\n- repo: local\n  hooks:\n  - id: c\n    <<: *b\n";
        assert_eq!(
            read("pre-commit", ".pre-commit-config.yaml", nested).unwrap(),
            ["sh tools/c.sh"]
        );
        let alias = "k: &k root\n? *k\n: client/\n";
        assert!(sets_key(&parsed("lefthook.yml", alias).unwrap(), &["root"]));
        assert!(!sets_key(
            &parsed("lefthook.yml", "k: rooted\n").unwrap(),
            &["root"]
        ));
        assert!(read("pre-commit", ".pre-commit-config.yaml", "a:\n  <<: 1\n").is_err());
    }
}
