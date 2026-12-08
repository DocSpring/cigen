//! Tag pipelines on CircleCI (`triggers: tags`, #36). CircleCI runs no job for a tag unless the
//! job's filters take tags, and needs a tag filter on every job a tagged job requires, so every
//! job of a workflow with `tags` gets one, its approvals, recorders and gate included, and so
//! does the setup job. The workflow's `when` decides which tags run it (`triggers.rs`); the
//! filter only lets tag pipelines through. A config with no `tags` gets none of this.
//!
//! A tag pipeline never skips and never records. A pass on a branch says nothing about a tag
//! (a job can read `<< pipeline.git.tag >>` or `$CIRCLE_TAG`, or use a context only releases
//! may, and none of that is in its hash), and a tag's branch is empty, so a record would land
//! under `branch::`, which the next tag's lookup finds first: one release's pass would skip the
//! next release's jobs. A tag is pushed once, so a scope per tag would almost never hit.
//!
//! The tag is read twice, as the plan's value and at run time: `<< pipeline.git.tag >>`
//! (from a quoted heredoc, `heredoc.rs`, never pasted into shell) or `$CIRCLE_TAG`, so a step
//! that sees either one treats the pipeline as a tag's.
//!
//! The filter is CircleCI's legacy `filters: { tags: { only: /.*/ } }`, which CircleCI marks
//! deprecated in favour of expression filters (STATUS.md's known problems): `filter()` is the
//! one place it's written.

use cigen::schema::Triggers;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// Whether any workflow runs for tags.
pub(crate) fn any(triggers: &BTreeMap<String, Triggers>) -> bool {
    triggers.values().any(|triggers| triggers.tags.is_some())
}

/// The filter that lets a job run in a tag pipeline: every tag (the workflow's `when` picks
/// which), and every branch, as with no filter.
pub(crate) fn filter() -> Value {
    let mut only = Mapping::new();
    only.insert("only".into(), "/.*/".into());
    let mut filters = Mapping::new();
    filters.insert("tags".into(), Value::Mapping(only));
    Value::Mapping(filters)
}

/// Gives every entry of a workflow's `jobs` the tag filter. A bare name becomes a mapping.
pub(crate) fn add_filters(entries: &mut [Value]) {
    for entry in entries {
        let (name, mut settings) = match entry {
            Value::String(name) => (Value::String(name.clone()), Mapping::new()),
            Value::Mapping(single) if single.len() == 1 => {
                let (name, settings) = single.iter().next().unwrap();
                let settings = settings.as_mapping().cloned().unwrap_or_default();
                (name.clone(), settings)
            }
            _ => continue,
        };
        settings.insert("filters".into(), filter());
        let mut wrapper = Mapping::new();
        wrapper.insert(name, Value::Mapping(settings));
        *entry = Value::Mapping(wrapper);
    }
}

/// Shell lines that set `$cigen_tag` to the pipeline's tag: the plan's value, or `$CIRCLE_TAG`
/// at run time. Empty in a branch pipeline.
pub(crate) fn read_tag() -> String {
    format!(
        "{}if [ -z \"$cigen_tag\" ]; then cigen_tag=\"${{CIRCLE_TAG:-}}\"; fi\n",
        crate::heredoc::read_value("cigen_tag", "pipeline.git.tag")
    )
}

/// Shell lines that end the step, and with `halt` the job too (keeping its result), in a tag
/// pipeline, saying why.
pub(crate) fn stop_recording(halt: bool) -> String {
    let stop = if halt {
        "  circleci step halt\n  exit 0\n"
    } else {
        "  exit 0\n"
    };
    format!(
        "{}if [ -n \"$cigen_tag\" ]; then\n  echo \"A tag pipeline records no pass.\"\n{stop}fi\n",
        read_tag()
    )
}

/// For the setup job's plan, with `tags`: the lines that read the tag, and the branch of its
/// `if` that runs `every_job` (a plan that counts no pass) in a tag pipeline. Without, nothing.
pub(crate) fn plan_test(tags: bool, every_job: &str) -> (String, String) {
    if !tags {
        return (String::new(), String::new());
    }
    (
        read_tag(),
        format!(
            "elif [ -n \"$cigen_tag\" ]; then\n  echo \"A tag pipeline, so every job runs: it never reuses a branch's passes\"\n  {every_job}\n"
        ),
    )
}

#[cfg(test)]
#[path = "tag_pipelines_tests.rs"]
mod tests;
