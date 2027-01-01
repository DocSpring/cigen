//! What a job uses and produces, read from its whole serialized config (steps, env, `with:`,
//! outputs, its provider block), so a step in any shape is seen.

use crate::github_expr::expressions;
use serde_yaml::{Mapping, Value};

use super::keys;
use crate::schema::Job;

/// A `needs` read in an expression: `needs.<job>…` (`target` the job), or one cigen can't tie
/// to a job (`needs.*`, `needs[expr]`, `toJSON(needs)`), which reads them all.
pub(super) struct NeedsRead {
    pub text: String,
    target: Option<String>,
}

impl NeedsRead {
    /// Whether it reads every need (`needs.*`, `needs[expr]`, `toJSON(needs)`), naming none.
    pub fn reads_every_need(&self) -> bool {
        self.target.is_none()
    }

    /// Whether it may read the job known by any of `names` (GitHub ids ignore case).
    pub fn reads_any(&self, names: &[&str]) -> bool {
        self.target
            .as_deref()
            .is_none_or(|target| names.iter().any(|name| name.eq_ignore_ascii_case(target)))
    }
}

/// One cache step: the keys a restore looks up, and those a save writes.
#[derive(Default)]
pub(super) struct CacheUse {
    pub exact: Vec<String>,
    pub prefixes: Vec<String>,
    /// CircleCI looks every key up as a prefix.
    pub prefix_only: bool,
    pub saves: Vec<String>,
    /// The step fails on a miss (`fail-on-cache-miss`), or the job reads its `cache-hit`.
    pub depends_on_hit: bool,
}

#[derive(Default)]
pub(super) struct Uses {
    pub needs_reads: Vec<NeedsRead>,
    /// Artifact downloads.
    pub downloads: Vec<Download>,
    /// Artifact uploads by name; `None` is one cigen can't name.
    pub uploads: Vec<Option<String>>,
    pub caches: Vec<CacheUse>,
    pub attaches_workspace: bool,
    pub persists_workspace: bool,
}

impl Uses {
    pub fn of(job: &Job, provider: &str) -> Self {
        let mut uses = Uses::default();
        let mut reads_cache_hit = false;
        uses.walk(&super::job_value(job, provider), &mut reads_cache_hit);
        if reads_cache_hit {
            for cache in uses
                .caches
                .iter_mut()
                .filter(|cache| !cache.exact.is_empty())
            {
                cache.depends_on_hit = true;
            }
        }
        uses
    }

    /// What a list of steps uses, such as a command's.
    pub fn of_steps(steps: &[crate::schema::Step]) -> Self {
        let mut uses = Uses::default();
        let value = serde_yaml::to_value(steps).unwrap_or(Value::Null);
        uses.walk(&value, &mut false);
        uses
    }

    /// What `job`'s own steps produce, and what its `when_skipped` stand-in's steps do, apart: the
    /// stand-in runs exactly when the job skips.
    pub fn of_job_and_stand_in(job: &Job, provider: &str) -> (Self, Self) {
        let mut own = job.clone();
        let stand_in = own.when_skipped.take();
        let mut steps = Uses::default();
        if let Some(stand_in) = stand_in {
            let value = serde_yaml::to_value(&stand_in.steps).unwrap_or(Value::Null);
            steps.walk(&value, &mut false);
        }
        (Self::of(&own, provider), steps)
    }

    fn walk(&mut self, value: &Value, reads_cache_hit: &mut bool) {
        match value {
            Value::String(text) => {
                for expression in expressions(text) {
                    *reads_cache_hit |= expression.contains("cache-hit");
                    self.needs_reads.extend(needs_reads(expression));
                }
            }
            Value::Sequence(items) => items
                .iter()
                .for_each(|item| self.walk(item, reads_cache_hit)),
            Value::Mapping(map) => {
                self.step(map);
                for (key, value) in map {
                    // `if:` is an expression without `${{ }}`.
                    if key.as_str() == Some("if")
                        && let Value::String(text) = value
                        && !text.contains("${{")
                    {
                        *reads_cache_hit |= text.contains("cache-hit");
                        self.needs_reads.extend(needs_reads(text));
                    }
                    self.walk(value, reads_cache_hit);
                }
            }
            Value::Tagged(tagged) => self.walk(&tagged.value, reads_cache_hit),
            _ => {}
        }
    }

    /// Records `map` if it's a step cigen recognizes.
    fn step(&mut self, map: &Mapping) {
        if map.contains_key("attach_workspace") {
            self.attaches_workspace = true;
        }
        if map.contains_key("persist_to_workspace") {
            self.persists_workspace = true;
        }
        if let Some(Value::Mapping(restore)) = map.get("restore_cache") {
            let mut keys = strings(restore.get("keys"));
            keys.extend(strings(restore.get("key")));
            self.caches.push(CacheUse {
                exact: keys,
                prefix_only: true,
                ..Default::default()
            });
        }
        if let Some(Value::Mapping(save)) = map.get("save_cache") {
            self.caches.push(CacheUse {
                saves: strings(save.get("key")),
                ..Default::default()
            });
        }
        let Some(action) = map.get("uses").and_then(Value::as_str) else {
            return;
        };
        let action = crate::action_inputs::action(action);
        // Keys in any case, as GitHub matches them (#668). Inputs set twice in two cases read as
        // none: a download of any artifact, an upload of the default name.
        let with = crate::action_inputs::yaml_inputs(map.get("with")).unwrap_or_default();
        let input = |name: &str| with.get(name).map(|value| scalar(value));
        match action.as_str() {
            "actions/download-artifact" => self.downloads.push(match input("pattern") {
                Some(pattern) => Download {
                    name: None,
                    pattern: Some(pattern),
                },
                None => Download {
                    name: input("name"),
                    pattern: None,
                },
            }),
            "actions/upload-artifact" => {
                self.uploads
                    .push(Some(input("name").unwrap_or_else(|| "artifact".into())));
            }
            "actions/cache" | "actions/cache/restore" | "actions/cache/save" => {
                let key = strings(with.get("key").copied());
                let mut cache = CacheUse::default();
                if action != "actions/cache/save" {
                    cache.exact = key.clone();
                    cache.prefixes = strings(with.get("restore-keys").copied());
                    cache.depends_on_hit =
                        input("fail-on-cache-miss").is_some_and(|value| value.trim() != "false");
                }
                if action != "actions/cache/restore" {
                    cache.saves = key;
                }
                self.caches.push(cache);
            }
            _ => {}
        }
    }
}

/// An `actions/download-artifact` step. A download with no `name` (one with a `pattern`, or
/// with neither) is taken to fetch any artifact: a pattern isn't matched against names.
#[derive(Debug, Default, Clone)]
pub struct Download {
    pub name: Option<String>,
    pub pattern: Option<String>,
}

impl Download {
    /// What it downloads, for a refusal's reason.
    pub fn describe(&self) -> String {
        match (&self.name, &self.pattern) {
            (Some(name), _) => format!("artifact `{name}`"),
            (None, Some(pattern)) => format!("artifacts matching `{pattern}`"),
            (None, None) => "every artifact".to_string(),
        }
    }
}

/// Whether a download could fetch an upload: by name, or any when either has none.
pub(super) fn same_artifact(download: &Option<String>, upload: &Option<String>) -> bool {
    match (download, upload) {
        (Some(download), Some(upload)) => keys::could_match(download, upload, false),
        _ => true,
    }
}

fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => serde_yaml::to_string(other)
            .unwrap_or_default()
            .trim()
            .to_string(),
    }
}

/// Each non-empty line of a string, or each string of a list.
fn strings(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Sequence(items)) => items.iter().flat_map(|item| strings(Some(item))).collect(),
        Some(value) => scalar(value)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(String::from)
            .collect(),
        None => Vec::new(),
    }
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Every use of the `needs` context in a GitHub expression.
pub(super) fn needs_reads(expression: &str) -> Vec<NeedsRead> {
    let lower = expression.to_ascii_lowercase();
    let mut reads = Vec::new();
    let mut from = 0;
    while let Some(found) = lower[from..].find("needs") {
        let start = from + found;
        let end = start + "needs".len();
        from = end;
        let before = lower[..start].chars().next_back();
        if before.is_some_and(|c| is_name_char(c) || c == '.') {
            continue;
        }
        let after = &expression[end..];
        if after.chars().next().is_some_and(is_name_char) {
            continue;
        }
        let rest = after.trim_start();
        let target = if let Some(member) = rest.strip_prefix('.') {
            let name: String = member
                .trim_start()
                .chars()
                .take_while(|c| is_name_char(*c))
                .collect();
            (!name.is_empty()).then_some(name)
        } else if let Some(index) = rest.strip_prefix('[') {
            let index = index.trim_start();
            index
                .chars()
                .next()
                .filter(|q| *q == '\'' || *q == '"')
                .and_then(|quote| {
                    let body = &index[1..];
                    body.find(quote).map(|close| body[..close].to_string())
                })
        } else {
            None
        };
        let text = match &target {
            Some(target) => format!("needs.{target}"),
            None => expression.trim().to_string(),
        };
        reads.push(NeedsRead { text, target });
    }
    reads
}
