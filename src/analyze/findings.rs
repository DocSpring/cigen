//! Running one rule over every workflow, job or step (its scope), in document order, and
//! turning each place it fires into a finding: evidence, rendered edits and their diff.

use super::edits::{self, Edit};
use super::eval::{Programs, Scope, to_cel};
use super::facts::Workflow;
use super::positions::Seg;
use super::rule::{
    Assurance, Category, CigenSupport, Detection, Level, Rule, Scope as RuleScope, Verify,
};
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value as Json;
use serde_yaml::Value;

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    /// A fingerprint: the rule and where it fired (file, job, step), never a line number, so
    /// it survives unrelated edits and a baseline can name it.
    pub id: String,
    pub rule: String,
    pub version: u32,
    pub title: String,
    pub category: Category,
    pub cigen: CigenSupport,
    pub impact: Level,
    pub detection: Detection,
    pub confidence: Level,
    pub assurance: Assurance,
    pub evidence: Vec<Evidence>,
    /// Empty when cigen can't place an edit exactly: follow `prompt` instead.
    pub edits: Vec<Edit>,
    /// The edits as a unified diff, when cigen can apply them all (a `pin` needs `--fix`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    pub prompt: String,
    pub why: String,
    pub verify: Vec<Verify>,
    pub references: Vec<String>,
    /// Not in the baseline.
    pub new: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Evidence {
    pub file: String,
    pub line: usize,
    pub text: String,
}

pub fn run(rule: &Rule, repo: &Json, workflows: &[Workflow]) -> Result<Vec<Finding>> {
    let programs = Programs::default();
    let repo = to_cel(repo)?;
    let mut found = Vec::new();
    for workflow in workflows {
        let wf = to_cel(&workflow.facts)?;
        let mut places: Vec<(Vec<Seg>, String, Scope)> = Vec::new();
        match rule.scope {
            RuleScope::Workflow => places.push((
                Vec::new(),
                format!("{}:{}", rule.id, workflow.file),
                Scope::new(&programs, &[("repo", &repo), ("workflow", &wf)]),
            )),
            RuleScope::Job | RuleScope::Step => {
                for job in &workflow.jobs {
                    let jf = to_cel(&job.facts)?;
                    let job_path = vec![Seg::Key("jobs".into()), Seg::Key(job.id.clone())];
                    let job_id = format!("{}:{}:{}", rule.id, workflow.file, job.id);
                    if rule.scope == RuleScope::Job {
                        let vars = [("repo", &repo), ("workflow", &wf), ("job", &jf)];
                        places.push((job_path, job_id, Scope::new(&programs, &vars)));
                        continue;
                    }
                    for (index, step) in job.steps.iter().enumerate() {
                        let sf = to_cel(step)?;
                        let mut path = job_path.clone();
                        path.extend([Seg::Key("steps".into()), Seg::Index(index)]);
                        let label = step["action"]
                            .as_str()
                            .filter(|a| !a.is_empty())
                            .unwrap_or("run");
                        let vars = [
                            ("repo", &repo),
                            ("workflow", &wf),
                            ("job", &jf),
                            ("step", &sf),
                        ];
                        places.push((
                            path,
                            format!("{job_id}:{index}:{label}"),
                            Scope::new(&programs, &vars),
                        ));
                    }
                }
            }
        }
        for (path, id, scope) in places {
            let applies = match &rule.when {
                Some(when) => scope.test(when)?,
                None => true,
            };
            if applies && scope.test(&rule.fires)? {
                found.push(
                    finding(rule, workflow, &path, id, &scope)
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
    path: &[Seg],
    id: String,
    scope: &Scope,
) -> Result<Finding> {
    let mut at = path.to_vec();
    at.extend(rule.evidence.at.iter().map(|seg| seg_of(seg)));
    let node = workflow.nodes.get(&at).or_else(|| workflow.nodes.get(path));
    let evidence = Evidence {
        file: workflow.file.clone(),
        line: node.map(|node| node.key_line).unwrap_or(1),
        text: scope.render(&rule.evidence.text)?,
    };
    let mut rendered = Vec::new();
    for spec in &rule.fix.edits {
        if let Some(when) = &spec.when
            && !scope.test(when)?
        {
            continue;
        }
        let mut segs = path.to_vec();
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
    // The diff of every edit cigen can place without the network; any it can't place empties
    // the list, so an agent never applies half a fix.
    let mut text = workflow.text.clone();
    let mut placed = true;
    for edit in rendered
        .iter()
        .filter(|edit| edit.op != super::rule::EditOp::Pin)
    {
        match edits::apply(&text, edit, None)? {
            Some(next) => text = next,
            None => placed = false,
        }
    }
    let diff = (placed && text != workflow.text).then(|| {
        similar::TextDiff::from_lines(&workflow.text, &text)
            .unified_diff()
            .header(
                &format!("a/{}", workflow.file),
                &format!("b/{}", workflow.file),
            )
            .to_string()
    });
    if !placed {
        rendered.clear();
    }
    let verify = rule
        .verify
        .iter()
        .map(|verify| {
            Ok(Verify {
                run: scope.render(&verify.run)?,
                expect: verify.expect,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Finding {
        id,
        rule: rule.id.clone(),
        version: rule.version,
        title: rule.title.clone(),
        category: rule.category,
        cigen: rule.cigen,
        impact: rule.impact,
        detection: rule.detection,
        confidence: rule.confidence,
        assurance: rule.assurance,
        evidence: vec![evidence],
        edits: rendered,
        diff,
        prompt: scope.render(rule.fix.prompt.trim_end())?,
        why: rule.why.trim_end().to_string(),
        verify,
        references: rule.references.clone(),
        new: true,
    })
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
