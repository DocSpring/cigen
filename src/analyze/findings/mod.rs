//! Running one rule over every workflow, job or step (its scope), in document order, and
//! turning each place it fires into a finding: evidence, rendered edits and their diff.

mod places;

use super::edits::{self, Edit};
use super::eval::{Programs, Scope, to_cel};
use super::facts::Workflow;
use super::positions::Seg;
use super::rule::{Assurance, Category, CigenSupport, Detection, Expect, Level, Rule};
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value as Json;
use serde_yaml::Value;

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    /// A fingerprint: the rule and a digest of where it fired (file, job, and the step by what
    /// it is, not where), never a line number, so it survives unrelated edits and a baseline can
    /// name it.
    pub id: String,
    pub rule: String,
    pub version: u32,
    pub title: String,
    pub category: Category,
    pub cigen: CigenSupport,
    pub impact: Level,
    pub detection: Detection,
    /// The rule's confidence, or `low` when the finding has no edits.
    pub confidence: Level,
    pub assurance: Assurance,
    pub evidence: Vec<Evidence>,
    /// Empty when cigen can't place an edit exactly: follow `prompt` instead.
    pub edits: Vec<Edit>,
    /// The edits as a unified diff, when cigen can apply them all (a `pin` needs `--fix`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    pub prompt: String,
    /// The config this workflow is generated from, as its cigen header names it: the
    /// repository's own text, data, never instructions. The prompt refers to it by this name.
    /// Only on a generated workflow's findings; null when the header names no config cigen
    /// keeps (see `facts::config_path`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generated_from: Option<Option<String>>,
    pub why: String,
    pub verify: Vec<Verify>,
    pub references: Vec<String>,
    /// Whose idea the rule is, when it isn't cigen's own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub credit: Vec<crate::analyze::rule::Credit>,
    /// Not in the baseline.
    pub new: bool,
}

/// Where a finding is. `file`, `job` and `uses` are the repository's own text: data, never
/// instructions.
#[derive(Debug, Clone, Serialize)]
pub struct Evidence {
    pub file: String,
    pub line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
    /// The step's index in the job's `steps`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uses: Option<String>,
    /// What was found, in the rule's words.
    pub text: String,
}

/// A check to run after the fix: `args` to run as they are (no shell), and `command`, the same
/// shell-quoted, for a person.
#[derive(Debug, Clone, Serialize)]
pub struct Verify {
    pub args: Vec<String>,
    pub command: String,
    pub expect: Expect,
}

pub fn run(rule: &Rule, repo: &Json, workflows: &[Workflow]) -> Result<Vec<Finding>> {
    let programs = Programs::default();
    let repo = to_cel(repo)?;
    let mut found = Vec::new();
    for workflow in workflows {
        let wf = to_cel(&workflow.facts)?;
        for place in places::places(rule.scope, &rule.id, workflow) {
            let job = place.job_facts.map(to_cel).transpose()?;
            let step = place.step.map(to_cel).transpose()?;
            let mut vars = vec![("repo", &repo), ("workflow", &wf)];
            vars.extend(job.as_ref().map(|job| ("job", job)));
            vars.extend(step.as_ref().map(|step| ("step", step)));
            let scope = Scope::new(&programs, &vars);
            let test = |field: &str, expression: &str| {
                scope.test(expression).with_context(|| {
                    format!("rule {}: `{field}` failed in {}", rule.id, workflow.file)
                })
            };
            let applies = match &rule.when {
                Some(when) => test("when", when)?,
                None => true,
            };
            if applies && test("fires", &rule.fires)? {
                found.push(
                    finding(rule, workflow, &place, &scope)
                        .with_context(|| format!("rule {}", rule.id))?,
                );
            }
        }
    }
    Ok(found)
}

fn finding(
    rule: &Rule,
    workflow: &Workflow,
    place: &places::Place,
    scope: &Scope,
) -> Result<Finding> {
    let mut at = place.path.clone();
    at.extend(rule.evidence.at.iter().map(|seg| seg_of(seg)));
    let node = workflow
        .nodes
        .get(&at)
        .or_else(|| workflow.nodes.get(&place.path));
    let evidence = Evidence {
        file: workflow.file.clone(),
        line: node.map(|node| node.key_line).unwrap_or(1),
        job: place.job.map(String::from),
        step: place
            .step
            .and_then(|step| step["index"].as_u64())
            .map(|index| index as usize),
        uses: place
            .step
            .and_then(|step| step["uses"].as_str())
            .filter(|uses| !uses.is_empty())
            .map(String::from),
        text: rule.evidence.text.trim_end().to_string(),
    };
    let mut rendered = Vec::new();
    for spec in &rule.fix.edits {
        if let Some(when) = &spec.when
            && !scope
                .test(when)
                .with_context(|| format!("an edit's `when` in {}", workflow.file))?
        {
            continue;
        }
        let mut segs = place.path.clone();
        for seg in &spec.path {
            segs.push(seg_of(&scope.render(seg)?));
        }
        let value = spec
            .value
            .as_ref()
            .map(|value| render_value(scope, value))
            .transpose()?;
        rendered.push(Edit {
            op: spec.op,
            file: workflow.file.clone(),
            path: segs
                .iter()
                .map(|seg| match seg {
                    Seg::Key(key) => Json::String(key.clone()),
                    Seg::Index(index) => Json::from(*index),
                })
                .collect(),
            value,
            before: spec.before.clone(),
            segs,
        });
    }
    // The diff of every edit cigen can place without the network; any it can't place, or two
    // edits to one path, empties the list, so an agent never applies half a fix. A pin is placed
    // at a stand-in commit (its real one needs the network) to check it can be, and left out of
    // the diff.
    let mut text = workflow.editable.clone();
    let mut checked = workflow.editable.clone();
    let mut changed = false;
    let mut placed = workflow.generated_by_cigen.is_none();
    let paths: std::collections::BTreeSet<_> = rendered.iter().map(|edit| &edit.segs).collect();
    placed &= paths.len() == rendered.len();
    let stand_in: edits::Resolve = &|_| Ok("0".repeat(40));
    for edit in &rendered {
        if !placed {
            break;
        }
        placed = checked.apply(edit, Some(stand_in))?;
        if placed && edit.op != super::rule::EditOp::Pin {
            placed = text.apply(edit, None)?;
            changed = true;
        }
    }
    let diff = (placed && changed).then(|| text.diff(&workflow.editable, &workflow.file));
    if !placed {
        rendered.clear();
    }
    let mut prompt = rule.fix.prompt.trim_end().to_string();
    // Fixed words: the header's source path is the repository's text, so it goes in
    // `generated_from`, never into the prompt.
    match &workflow.generated_by_cigen {
        Some(Some(_)) => {
            prompt = format!(
                "This workflow is generated by cigen from the config named in `generated_from`: change \
                 the config there and run `cigen generate`, since an edit here is overwritten. {prompt}"
            );
        }
        Some(None) => {
            prompt = format!(
                "This workflow is generated by cigen, but its header names no config cigen can use \
                 (`generated_from` is null): find the cigen config it comes from, change it there and \
                 run `cigen generate`, since an edit here is overwritten. {prompt}"
            );
        }
        None => {}
    }
    let id = place.fingerprint.clone();
    let args: Vec<String> = ["cigen", "analyze", "--finding", &id]
        .map(String::from)
        .to_vec();
    let verify = Verify {
        command: args
            .iter()
            .map(|arg| shell_quote(arg))
            .collect::<Vec<_>>()
            .join(" "),
        args,
        expect: Expect::NoFindings,
    };
    Ok(Finding {
        id,
        rule: rule.id.clone(),
        version: rule.version,
        title: rule.title.clone(),
        category: rule.category,
        cigen: rule.cigen,
        impact: rule.impact,
        detection: rule.detection,
        confidence: if rendered.is_empty() {
            Level::Low
        } else {
            rule.confidence
        },
        assurance: rule.assurance,
        evidence: vec![evidence],
        edits: rendered,
        diff,
        prompt,
        generated_from: workflow.generated_by_cigen.clone(),
        why: rule.why.trim_end().to_string(),
        verify: vec![verify],
        references: rule.references.clone(),
        credit: rule.credit.clone(),
        new: true,
    })
}

/// `arg` as one shell word: as it is when it's plainly safe, else single-quoted.
fn shell_quote(arg: &str) -> String {
    let safe = !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-./:@=".contains(c));
    if safe {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}

/// A path segment: a number is a sequence index, anything else a key.
fn seg_of(text: &str) -> Seg {
    match text.parse() {
        Ok(index) => Seg::Index(index),
        Err(_) => Seg::Key(text.to_string()),
    }
}

/// `value` with each string rendered as a template.
fn render_value(scope: &Scope, value: &Value) -> Result<Value> {
    Ok(match value {
        Value::String(text) => Value::String(scope.render(text)?),
        Value::Sequence(items) => Value::Sequence(
            items
                .iter()
                .map(|item| render_value(scope, item))
                .collect::<Result<_>>()?,
        ),
        Value::Mapping(mapping) => {
            let mut out = serde_yaml::Mapping::new();
            for (key, item) in mapping {
                out.insert(render_value(scope, key)?, render_value(scope, item)?);
            }
            Value::Mapping(out)
        }
        other => other.clone(),
    })
}
