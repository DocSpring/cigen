//! A rule: one file in `analyze/rules/<id>.yml`, embedded in the binary at build time
//! (`build.rs`), so the scheduled job's latest cigen carries the latest rules. The format is
//! documented in `analyze/CONTRIBUTING.md`; every field is checked when the rules load.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_yaml::Value;

include!(concat!(env!("OUT_DIR"), "/analyze_rules.rs"));

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    /// Bumped when the rule's logic changes, so its findings show as new once.
    pub version: u32,
    pub title: String,
    pub category: Category,
    pub providers: Vec<String>,
    /// Whether cigen does this out of the box (`generates`) or can only recommend it.
    pub cigen: CigenSupport,
    pub impact: Level,
    pub detection: Detection,
    /// Whether an agent may apply the edits unattended (`high`) or must judge them (`low`).
    pub confidence: Level,
    /// `lower` when the fix runs fewer checks: a person decides.
    pub assurance: Assurance,
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub scope: Scope,
    /// CEL: whether the rule applies to this node at all. Defaults to true.
    #[serde(default)]
    pub when: Option<String>,
    /// CEL: whether it fires on this node.
    pub fires: String,
    pub evidence: Evidence,
    pub why: String,
    pub fix: Fix,
    pub verify: Vec<Verify>,
    pub references: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Speed,
    Cost,
    Cache,
    Reliability,
    Hygiene,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CigenSupport {
    Generates,
    Recommends,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Detection {
    Static,
    History,
    Online,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Assurance {
    Same,
    Lower,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Active,
    Retired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Workflow,
    Job,
    Step,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    /// The node to point at, relative to the scope's node; the scope's node when empty.
    #[serde(default)]
    pub at: Vec<String>,
    /// A template (`%{cel}`) saying what was found.
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fix {
    /// A template: what to do, for an agent that can't apply the edits as they are.
    pub prompt: String,
    #[serde(default)]
    pub edits: Vec<EditSpec>,
}

/// One edit, relative to the scope's node. Path segments and string values are templates.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditSpec {
    pub op: EditOp,
    pub path: Vec<String>,
    /// For `set`: the YAML value.
    #[serde(default)]
    pub value: Option<Value>,
    /// For `set` of a new key: the sibling key to insert it before, when there is one.
    #[serde(default)]
    pub before: Option<String>,
    /// CEL: only when this is true.
    #[serde(default)]
    pub when: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditOp {
    /// Set a key (adding it, and any missing parent mappings, when it's missing).
    Set,
    /// Remove a key whose value is a scalar.
    Remove,
    /// Pin the `uses:` at `path` to the commit its ref names now (resolved by `--fix`).
    Pin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verify {
    /// A template: the command to run after the edit.
    pub run: String,
    pub expect: Expect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expect {
    NoFindings,
    Exit0,
}

/// Every rule cigen carries, sorted by id, each checked: the id matches its file, the
/// expressions compile, an edit's op has what it needs.
pub fn all() -> Result<Vec<Rule>> {
    let mut rules = Vec::new();
    for (file, text) in RULE_FILES {
        let rule: Rule =
            serde_yaml::from_str(text).with_context(|| format!("reading rule {file}"))?;
        let expected = file.trim_end_matches(".yml");
        if rule.id != expected {
            bail!("rule {file} has id `{}`, not `{expected}`", rule.id);
        }
        for expression in [Some(&rule.fires), rule.when.as_ref()]
            .into_iter()
            .flatten()
        {
            super::eval::compile(expression).with_context(|| format!("rule {file}"))?;
        }
        for edit in &rule.fix.edits {
            if (edit.op == EditOp::Set) != edit.value.is_some() {
                bail!("rule {file}: a `set` edit needs a `value`, and only a `set` takes one");
            }
        }
        rules.push(rule);
    }
    rules.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(rules)
}

#[cfg(test)]
#[path = "rule_tests.rs"]
mod tests;
