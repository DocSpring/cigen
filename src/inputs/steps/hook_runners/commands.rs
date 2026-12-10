//! The commands a git hook runner's config runs, read as a step's are (#558 review): lefthook's
//! `run:` values and a local pre-commit or prek hook's `entry` with its `args`. A command with a
//! glob, a loop or a computed name then makes the job always run, as in a step.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

/// lefthook's templates (`{staged_files}`, `{0}`): the files it passes, which name none itself.
static TEMPLATE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\{[A-Za-z0-9_]+\}").expect("a valid regex"));

/// pre-commit languages whose `entry` isn't a command: a regex (`pygrep`), a message (`fail`).
const NOT_COMMANDS: &[&str] = &["pygrep", "fail"];

/// The commands config `name` of `runner`, with text `text`, runs. `Err` says why cigen can't
/// read them.
pub(super) fn commands(runner: &str, name: &str, text: &str) -> Result<Vec<String>, String> {
    let parsed: Value = if name.ends_with(".toml") {
        toml::from_str(text).map_err(|_| "a TOML file cigen can't parse".to_string())?
    } else {
        serde_yaml::from_str(text).map_err(|_| "a file cigen can't parse".to_string())?
    };
    let mut out = Vec::new();
    if runner == "lefthook" {
        runs(&parsed, &mut out);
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

/// Each `run` string anywhere in `value`.
fn runs(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                match (key.as_str(), item) {
                    ("run", Value::String(command)) => out.push(command.clone()),
                    _ => runs(item, out),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| runs(item, out)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::commands;

    #[test]
    fn reads_lefthook_runs_and_local_entries() {
        let lefthook =
            "pre-commit:\n  commands:\n    lint:\n      run: sh tools/a.sh {staged_files}\n";
        assert_eq!(
            commands("lefthook", "lefthook.yml", lefthook).unwrap(),
            ["sh tools/a.sh "]
        );
        let toml = "[pre-commit.commands.lint]\nrun = \"sh tools/b.sh\"\n";
        assert_eq!(
            commands("lefthook", "lefthook.toml", toml).unwrap(),
            ["sh tools/b.sh"]
        );
        let pre_commit = "repos:\n- repo: local\n  hooks:\n  - id: a\n    entry: sh tools/a.sh\n    \
                          args: [--x, \"it's\"]\n    language: system\n  - id: b\n    entry: 'TODO'\n    \
                          language: pygrep\n- repo: https://github.com/pre-commit/pre-commit-hooks\n  \
                          hooks:\n  - id: c\n";
        assert_eq!(
            commands("pre-commit", ".pre-commit-config.yaml", pre_commit).unwrap(),
            ["sh tools/a.sh '--x' 'it'\\''s'"]
        );
        assert!(commands("lefthook", "lefthook.yml", "a: [").is_err());
    }
}
