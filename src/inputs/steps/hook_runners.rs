//! Git hook runners a step runs (#544): `pre-commit run` (and `prek`) and `lefthook run` read
//! their config when they run, and run the hooks it names, so their config and the project
//! scripts it runs are the step's inputs. A remote pre-commit hook is pinned by its `rev`,
//! which is in the config.
//!
//! Any command that names a runner counts, whatever its subcommand or how it's started
//! (`uv run pre-commit run`, `python -m pre_commit`, `npx lefthook run`): a config that's
//! hashed where it wasn't needed only costs a rerun.
//!
//! lefthook merges in the configs its `extends:` names (paths or globs, read in turn), and
//! fetches those its `remotes:` name from a git repository at their `ref`. A remote whose `ref`
//! isn't a full commit, an `extends:` entry cigen can't place in the project, and a lefthook
//! config cigen can't parse make the hash a value used once.

use super::Walk;
use std::collections::BTreeSet;
use std::path::Path;

/// pre-commit's (and prek's) config files, at the project's root.
const PRE_COMMIT: [&str; 2] = [".pre-commit-config.yaml", ".pre-commit-config.yml"];

/// lefthook's config files, at the project's root: each format, with or without a leading
/// dot, and the `-local` copies it merges in.
const LEFTHOOK: [&str; 20] = [
    "lefthook.yml",
    ".lefthook.yml",
    "lefthook.yaml",
    ".lefthook.yaml",
    "lefthook.toml",
    ".lefthook.toml",
    "lefthook.json",
    ".lefthook.json",
    "lefthook.jsonc",
    ".lefthook.jsonc",
    "lefthook-local.yml",
    ".lefthook-local.yml",
    "lefthook-local.yaml",
    ".lefthook-local.yaml",
    "lefthook-local.toml",
    ".lefthook-local.toml",
    "lefthook-local.json",
    ".lefthook-local.json",
    "lefthook-local.jsonc",
    ".lefthook-local.jsonc",
];

/// The directories lefthook runs a hook's `scripts` from.
const LEFTHOOK_SCRIPTS: [&str; 2] = [".lefthook", ".lefthook-local"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Runner {
    PreCommit,
    Lefthook,
}

impl Walk<'_> {
    /// Adds the config of each hook runner a command among `tokens` names, and the project
    /// files its hooks run, to the job's files. A `--config` or `-c` file is read from each of
    /// `dirs`, where the step may be.
    pub(super) fn hook_runners(&mut self, tokens: &[String], dirs: &BTreeSet<String>) {
        let Some(root) = self.root else {
            return;
        };
        let commands =
            tokens.split(|token| crate::inputs::paths::SEPARATORS.contains(&token.as_str()));
        for words in commands {
            let Some(runner) = words.iter().find_map(|word| runner(word)) else {
                continue;
            };
            let mut configs: Vec<String> = match runner {
                Runner::PreCommit => PRE_COMMIT.iter().map(ToString::to_string).collect(),
                Runner::Lefthook => LEFTHOOK.iter().map(ToString::to_string).collect(),
            };
            if let Some(named) = config_option(words) {
                configs.extend(dirs.iter().map(|dir| in_dir(dir, named)));
            }
            let mut seen = BTreeSet::new();
            for config in configs {
                self.hook_config(root, runner, &config, &mut seen);
            }
            if runner == Runner::Lefthook {
                for dir in LEFTHOOK_SCRIPTS {
                    if crate::tree::is_dir(root, Path::new(dir)).unwrap_or(false) {
                        self.add_pattern(format!("{dir}/**"), super::step_patterns::HOOK_SCRIPTS);
                    }
                }
            }
        }
    }
}

impl Walk<'_> {
    /// Adds `config`, if it exists, the project files its hooks run, and for lefthook the
    /// configs it extends, each once (`seen`).
    fn hook_config(
        &mut self,
        root: &Path,
        runner: Runner,
        config: &str,
        seen: &mut BTreeSet<String>,
    ) {
        if !seen.insert(config.to_string()) {
            return;
        }
        let Ok(Some(text)) = crate::tree::read_to_string(root, Path::new(config)) else {
            return;
        };
        self.files.insert(config.to_string());
        let Some(parsed) = parse(config, &text) else {
            if runner == Runner::Lefthook {
                self.unplaced.insert(format!(
                    "a lefthook config cigen can't read (`{config}`), which may extend or fetch other configs"
                ));
            }
            return;
        };
        for script in run_words(runner, &parsed) {
            if crate::tree::is_file(root, Path::new(&script)).unwrap_or(false) {
                self.files.insert(script);
            }
        }
        if runner != Runner::Lefthook {
            return;
        }
        if let Some(why) = moving_remote(&parsed) {
            self.unplaced
                .insert(format!("lefthook's `remotes:` in `{config}` {why}"));
        }
        for extended in strings(parsed.get("extends")) {
            let Some(path) = in_project(&extended) else {
                self.unplaced.insert(format!(
                    "a config lefthook's `extends:` in `{config}` names outside the project (`{extended}`)"
                ));
                continue;
            };
            if path.contains(['*', '?', '[', '{']) {
                self.add_pattern(path, super::step_patterns::HOOK_SCRIPTS);
            } else {
                self.hook_config(root, runner, &path, seen);
            }
        }
    }
}

/// `text`, the config at `config`, as YAML (JSON included) or TOML.
fn parse(config: &str, text: &str) -> Option<serde_yaml::Value> {
    if config.ends_with(".toml") {
        let table: toml::Table = toml::from_str(text).ok()?;
        return serde_yaml::to_value(table).ok();
    }
    serde_yaml::from_str(text).ok()
}

/// Why a lefthook config's `remotes:` (or older lefthook's single `remote:`) may fetch other
/// code on each run: a remote without a `ref`, which follows the default branch, one whose
/// `ref` isn't a full commit SHA, or a value that isn't the list or map lefthook reads.
fn moving_remote(config: &serde_yaml::Value) -> Option<String> {
    let mut remotes = Vec::new();
    if let Some(list) = config.get("remotes") {
        let Some(list) = list.as_sequence() else {
            return Some("isn't a list cigen can read".to_string());
        };
        remotes.extend(list);
    }
    if let Some(remote) = config.get("remote") {
        if !remote.is_mapping() {
            return Some("(`remote:`) isn't a map cigen can read".to_string());
        }
        remotes.push(remote);
    }
    for remote in remotes {
        let url = remote
            .get("git_url")
            .and_then(serde_yaml::Value::as_str)
            .unwrap_or("?");
        match remote.get("ref").and_then(serde_yaml::Value::as_str) {
            Some(rev) if rev.len() == 40 && rev.chars().all(|c| c.is_ascii_hexdigit()) => {}
            Some(rev) => return Some(format!("fetches `{url}` at `{rev}`, which may move")),
            None => {
                return Some(format!(
                    "fetches `{url}` at its default branch, which moves"
                ));
            }
        }
    }
    None
}

/// The strings `value` holds: one, or a list.
fn strings(value: Option<&serde_yaml::Value>) -> Vec<String> {
    match value {
        Some(serde_yaml::Value::String(text)) => vec![text.clone()],
        Some(serde_yaml::Value::Sequence(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(String::from))
            .collect(),
        _ => Vec::new(),
    }
}

/// `path` from the project's root, or None when cigen can't place it there: absolute, `~`, a
/// variable, or a climb out of the project.
fn in_project(path: &str) -> Option<String> {
    if path.starts_with(['/', '~']) || path.contains('$') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The runner `word` names, by its file name (`pre-commit`, `./bin/lefthook`) or as a Python
/// module (`pre_commit`).
fn runner(word: &str) -> Option<Runner> {
    let name = word
        .trim_matches(['"', '\''])
        .rsplit('/')
        .next()
        .unwrap_or(word);
    match name {
        "pre-commit" | "prek" | "pre_commit" => Some(Runner::PreCommit),
        "lefthook" => Some(Runner::Lefthook),
        _ => None,
    }
}

/// The value of a `--config`/`-c` option among `words` (`-c f`, `--config f`, `--config=f`).
fn config_option(words: &[String]) -> Option<&str> {
    let mut words = words.iter().map(String::as_str);
    while let Some(word) = words.next() {
        if word == "-c" || word == "--config" {
            return words.next();
        }
        if let Some(value) = word.strip_prefix("--config=") {
            return Some(value);
        }
    }
    None
}

/// `name` under `dir`, a directory relative to the root (`""` for the root itself).
fn in_dir(dir: &str, name: &str) -> String {
    match dir {
        "" => name.trim_start_matches("./").to_string(),
        dir => format!("{dir}/{}", name.trim_start_matches("./")),
    }
}

/// The words of the commands a config's hooks run, which may name project scripts: a
/// pre-commit `repo: local` hook's `entry`, and every lefthook `run`. Read from the root,
/// where both runners start their hooks.
fn run_words(runner: Runner, config: &serde_yaml::Value) -> Vec<String> {
    let mut commands = Vec::new();
    match runner {
        Runner::PreCommit => {
            let repos = config.get("repos").and_then(serde_yaml::Value::as_sequence);
            for repo in repos.into_iter().flatten() {
                if repo.get("repo").and_then(serde_yaml::Value::as_str) != Some("local") {
                    continue;
                }
                let hooks = repo.get("hooks").and_then(serde_yaml::Value::as_sequence);
                for hook in hooks.into_iter().flatten() {
                    commands.extend(hook.get("entry").and_then(serde_yaml::Value::as_str));
                }
            }
        }
        Runner::Lefthook => runs(config, &mut commands),
    }
    (commands.iter())
        .flat_map(|command| command.split_whitespace())
        .map(|word| {
            word.trim_matches(['"', '\''])
                .trim_start_matches("./")
                .to_string()
        })
        .filter(|word| !word.is_empty() && !word.starts_with(['-', '/', '$', '{']))
        .collect()
}

/// Every string under a `run` key, at any depth (lefthook's commands, jobs and groups).
fn runs<'a>(value: &'a serde_yaml::Value, out: &mut Vec<&'a str>) {
    match value {
        serde_yaml::Value::Mapping(map) => {
            for (key, value) in map {
                if key.as_str() == Some("run") {
                    out.extend(value.as_str());
                }
                runs(value, out);
            }
        }
        serde_yaml::Value::Sequence(items) => items.iter().for_each(|item| runs(item, out)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{Runner, config_option, in_project, moving_remote, parse, runner};

    fn run_words(runner: Runner, text: &str) -> Vec<String> {
        super::run_words(runner, &parse("x.yml", text).unwrap())
    }

    #[test]
    fn a_runner_is_found_by_its_file_or_module_name() {
        for word in [
            "pre-commit",
            "./bin/pre-commit",
            "prek",
            "pre_commit",
            "'pre-commit'",
        ] {
            assert!(runner(word) == Some(Runner::PreCommit), "{word}");
        }
        assert!(runner("node_modules/.bin/lefthook") == Some(Runner::Lefthook));
        assert!(runner("pre-commit-hooks").is_none());
    }

    #[test]
    fn only_a_remote_pinned_to_a_commit_holds() {
        let remote = |rest: &str| {
            parse(
                "x.yml",
                &format!("remotes:\n  - git_url: https://example.com/h\n{rest}"),
            )
            .unwrap()
        };
        assert!(moving_remote(&remote("    ref: v1\n")).is_some());
        assert!(moving_remote(&remote("")).is_some());
        let sha = "    ref: 0123456789abcdef0123456789abcdef01234567\n";
        assert!(moving_remote(&remote(sha)).is_none());
        assert!(moving_remote(&parse("x.yml", "pre-commit: {}\n").unwrap()).is_none());
        // Not a list, and older lefthook's single `remote:`.
        assert!(
            moving_remote(&parse("x.yml", "remotes: https://example.com/h\n").unwrap()).is_some()
        );
        let single = |rest: &str| {
            parse(
                "x.yml",
                &format!("remote:\n  git_url: https://example.com/h\n{rest}"),
            )
            .unwrap()
        };
        assert!(moving_remote(&single("  ref: v1\n")).is_some());
        assert!(moving_remote(&single("")).is_some());
        assert!(moving_remote(&single(&sha[2..])).is_none());
        assert!(moving_remote(&parse("x.yml", "remote: x\n").unwrap()).is_some());
    }

    #[test]
    fn an_extended_path_is_placed_in_the_project() {
        assert_eq!(
            in_project("./hooks/base.yml").as_deref(),
            Some("hooks/base.yml")
        );
        assert_eq!(in_project("hooks/*.yml").as_deref(), Some("hooks/*.yml"));
        for outside in ["/etc/l.yml", "~/l.yml", "$HOME/l.yml", "../l.yml"] {
            assert_eq!(in_project(outside), None, "{outside}");
        }
    }

    #[test]
    fn a_toml_config_is_read() {
        let config = parse(
            "lefthook.toml",
            "[pre-commit.commands.check]\nrun = 'sh scripts/c.sh'\n",
        )
        .unwrap();
        assert_eq!(
            super::run_words(Runner::Lefthook, &config),
            ["sh", "scripts/c.sh"]
        );
    }

    #[test]
    fn a_config_option_is_read_in_each_spelling() {
        let words = |text: &str| text.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(
            config_option(&words("pre-commit run -c ci/h.yaml")),
            Some("ci/h.yaml")
        );
        assert_eq!(
            config_option(&words("pre-commit run --config ci/h.yaml")),
            Some("ci/h.yaml")
        );
        assert_eq!(
            config_option(&words("pre-commit run --config=ci/h.yaml")),
            Some("ci/h.yaml")
        );
        assert_eq!(config_option(&words("pre-commit run -a")), None);
    }

    #[test]
    fn local_hooks_and_lefthook_runs_give_their_words() {
        let pre_commit = "repos:\n  - repo: local\n    hooks:\n      - id: lint\n        entry: ./scripts/lint.sh --fix\n  \
                          - repo: https://example.com/hooks\n    rev: v1\n    hooks:\n      - id: x\n        entry: remote.sh\n";
        assert_eq!(
            run_words(Runner::PreCommit, pre_commit),
            ["scripts/lint.sh"]
        );
        let lefthook = "pre-commit:\n  commands:\n    check:\n      run: sh scripts/check.sh {staged_files}\n  \
                        jobs:\n    - run: ruby tools/x.rb\n";
        assert_eq!(
            run_words(Runner::Lefthook, lefthook),
            ["sh", "scripts/check.sh", "ruby", "tools/x.rb"]
        );
    }
}
