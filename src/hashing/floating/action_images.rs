//! The images a Docker action from another repository runs (#851): `uses: owner/x@v1` is
//! hashed by the commit its ref points to, but its `action.yml` may name
//! `image: docker://x:tag`, or a Dockerfile that builds `FROM x:latest`, and the tag can move
//! to a new image while the commit stays. So cigen reads the action's files at that commit and
//! looks up each image's tag by digest, as a local Docker action's are (STATUS known problem 44).
//!
//! - An action that isn't a Docker action, or a digest-pinned image, needs no lookup.
//! - A file that can't be fetched or read, or an image that can't be looked up, makes the job
//!   run every time.
//! - When the ref itself can't be resolved, the action's own pin already makes the job run.
//!
//! A composite action from another repository may use other actions in turn (#859): each one's
//! ref is resolved like a top-level one, and what it runs is read at its commit, recursively,
//! so a nested tag that moves reruns the job. The plan hands the nested commits on, and the
//! job-start check (`actions_moved`) asks again for them too. A nested `./path` runs from the
//! caller's workspace, so cigen can't tie it to the action's commit: the job is unhashable, as
//! it is for a cycle, nesting deeper than 10, or anything it can't fetch, read or resolve.
//!
//! A composite action's `run:` steps are checked for what they download at run time (#926): a
//! download piped into a shell, a download by a program cigen doesn't model, or a package runner
//! fetching the registry's current version makes the job unhashable too. Nothing else in those
//! steps is read: the action is trusted to do the same at the same commit.

use super::action::{commit_of, files, in_parallel, is_commit};
use super::{Resolution, Source, fixed, image, unresolved};
use std::collections::BTreeMap;

/// The `toolchain` of the pin for what a remote action runs beyond its own commit: its images,
/// and the actions a composite one uses in turn (#859).
pub const ACTION_IMAGES: &str = "action-images";

/// How deep composite actions may call each other before cigen gives up: past it, the job is
/// unhashable. GitHub's own runner stops a little before.
const MOST_NESTED: usize = 10;

/// Something an action runs beyond its own commit, found in its files at that commit.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    /// An image looked up by digest (one pinned by digest is left out).
    Image(String),
    /// An action a composite action uses in turn (`uses` as written), and the commit its ref
    /// points to: `None` in a replay that takes refs as fixed.
    Action {
        uses: String,
        commit: Option<String>,
    },
}

/// Where nested refs' commits come from.
struct Lookup {
    /// The commits the job's plan resolved refs to.
    planned: BTreeMap<String, String>,
    /// Whether refs resolve now (`Source::Live`); otherwise a nested ref by tag or branch is
    /// taken as fixed when `assume_fixed`, and can't be resolved when not.
    live: bool,
    assume_fixed: bool,
}

impl Lookup {
    fn new(source: &Source) -> Self {
        Self {
            planned: super::action::planned_refs(),
            live: matches!(source, Source::Live),
            assume_fixed: match source {
                Source::Live => false,
                Source::AsOf { channels, .. } => channels.assume_fixed_images(),
                Source::Fixed { .. } => true,
            },
        }
    }

    /// The commit `reference` of `repository` points to, `None` when refs are taken as fixed.
    fn commit(&self, repository: &str, reference: &str) -> Result<Option<String>, String> {
        if is_commit(reference) {
            return Ok(Some(reference.to_string()));
        }
        let key = format!("{repository}@{reference}");
        if let Some(commit) = self.planned.get(&key).filter(|commit| is_commit(commit)) {
            return Ok(Some(commit.clone()));
        }
        if self.live {
            return super::action::commit_now(&key).map(Some);
        }
        if self.assume_fixed {
            return Ok(None);
        }
        Err(format!(
            "replay can't know where `{key}` pointed at a past commit"
        ))
    }
}

/// `uses` (`owner/repo[/path]@ref`) as its repository, directory and ref.
fn parse(uses: &str) -> Option<(String, String, &str)> {
    let (path, reference) = uses.split_once('@')?;
    let mut parts = path.splitn(3, '/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    if owner.is_empty() || repo.is_empty() || reference.is_empty() {
        return None;
    }
    let directory = parts.next().unwrap_or("").trim_end_matches('/').to_string();
    Some((format!("{owner}/{repo}"), directory, reference))
}

/// What the action `uses` (`owner/repo[/path]@ref`) runs beyond its own commit, from `source`:
/// its images' digests, and each action it uses in turn with that action's commit and what it
/// runs in turn (#859).
pub(super) fn resolve(
    uses: &str,
    given: Option<&super::ActionInputs>,
    source: &Source,
) -> Resolution {
    let name = format!("what action `{uses}` runs");
    let Some((repository, directory, reference)) = parse(uses) else {
        return unresolved(&name, "it isn't `owner/repo@ref`");
    };
    let key = format!("{repository}@{reference}");
    // A tag or branch's commit is known only now; replay can't know it at a past commit, and
    // the action's own pin already counts that.
    let commit = match (source, is_commit(reference)) {
        (_, true) => reference.to_string(),
        (Source::Live, false) => match commit_of(&key) {
            Some(commit) => commit,
            None => return fixed(&name),
        },
        (_, false) => return fixed(&name),
    };
    let lookup = Lookup::new(source);
    let given = given.cloned().unwrap_or_default();
    match walk(
        &lookup,
        &repository,
        &commit,
        &directory,
        &given,
        &mut Vec::new(),
    ) {
        Ok(parts) if parts.is_empty() => Resolution {
            value: "nothing to look up".to_string(),
            described: format!(
                "{name} at {commit}: no image or action from another repository, or all pinned by digest"
            ),
            release: None,
        },
        Ok(parts) => {
            let resolved: Vec<Resolution> = (parts.iter())
                .map(|part| match part {
                    Part::Image(reference) => image::resolve(reference, None, source),
                    Part::Action { uses, commit } => {
                        if let (Some(commit), Some((repository, _, reference))) =
                            (commit, parse(uses))
                            && !is_commit(reference)
                        {
                            super::action::note_nested(
                                &format!("{repository}@{reference}"),
                                commit,
                                &lookup.planned,
                            );
                        }
                        let commit = commit.as_deref().unwrap_or("not resolved");
                        Resolution {
                            value: format!("{uses} {commit}"),
                            described: format!("action `{uses}` (commit {commit})"),
                            release: None,
                        }
                    }
                })
                .collect();
            Resolution {
                value: (resolved.iter().map(|one| one.value.as_str()))
                    .collect::<Vec<_>>()
                    .join("\n"),
                described: format!(
                    "{name} at {commit}: {}",
                    (resolved.iter().map(|one| one.described.as_str()))
                        .collect::<Vec<_>>()
                        .join("; ")
                ),
                release: None,
            }
        }
        Err(why) => {
            let resolution = unresolved(&name, &why);
            if matches!(source, Source::Live) {
                crate::report::warn(
                    "unresolved_action_image",
                    resolution.described.clone(),
                    format!("warning: {}", resolution.described),
                );
            }
            resolution
        }
    }
}

/// Reads the files of every action in `uses` (`owner/repo[/path]@ref`) at its commit, and of
/// every action those use in turn, in parallel (#853), so resolving their pins afterwards sends
/// no request. Run after the refs are looked up: a ref that can't be resolved is left to its pin.
pub(super) fn prefetch(uses: &[&str]) {
    let mut targets = std::collections::BTreeSet::new();
    for uses in uses {
        let Some((repository, directory, reference)) = parse(uses) else {
            continue;
        };
        if let Some(commit) = commit_of(&format!("{repository}@{reference}")) {
            targets.insert((repository, commit, directory));
        }
    }
    let targets: Vec<_> = targets.into_iter().collect();
    let lookup = Lookup::new(&Source::Live);
    in_parallel(&targets, |(repository, commit, directory)| {
        let given = super::ActionInputs::new();
        let _ = walk(
            &lookup,
            repository,
            commit,
            directory,
            &given,
            &mut Vec::new(),
        );
    });
}

/// What the action in `directory` of `repository` runs at `commit` beyond its own files, in the
/// order its steps run: a Docker action's images, and for a composite action each action from
/// another repository it uses, followed by what that one runs, and each `docker://` image.
/// `given` holds the inputs the step that uses it gives in `with:`. `within` holds the actions
/// being read, for a cycle.
fn walk(
    lookup: &Lookup,
    repository: &str,
    commit: &str,
    directory: &str,
    given: &super::ActionInputs,
    within: &mut Vec<String>,
) -> Result<Vec<Part>, String> {
    let at = |file: &str| -> String {
        if directory.is_empty() {
            file.to_string()
        } else {
            format!("{directory}/{file}")
        }
    };
    let this = format!("{repository}/{directory}@{commit}");
    if within.contains(&this) {
        return Err(format!(
            "actions use each other in a cycle: {} → {this}",
            within.join(" → ")
        ));
    }
    if within.len() >= MOST_NESTED {
        return Err(format!(
            "actions use each other more than {MOST_NESTED} deep: {} → {this}",
            within.join(" → ")
        ));
    }
    let fetch = |file: &str| files::at_commit(repository, commit, file);
    let mut metadata = None;
    for file in ["action.yml", "action.yaml"] {
        if let Some(text) = fetch(&at(file))? {
            metadata = Some((at(file), text));
            break;
        }
    }
    let dockerfile = match metadata {
        // A directory with a Dockerfile and no metadata builds it.
        None => at("Dockerfile"),
        Some((file, text)) => {
            let metadata: serde_yaml::Value = serde_yaml::from_str(&text)
                .map_err(|error| format!("`{repository}/{file}` isn't valid YAML: {error}"))?;
            let runs = &metadata["runs"];
            match runs["using"].as_str() {
                Some("docker") => {}
                Some("composite") => {
                    within.push(this);
                    let inputs = inputs(&metadata, given);
                    let steps = composite(lookup, repository, &file, runs, &inputs, within);
                    within.pop();
                    return steps;
                }
                _ => return Ok(Vec::new()),
            }
            let Some(image) = runs["image"].as_str() else {
                return Err(format!(
                    "`{repository}/{file}` names a Docker action with no image"
                ));
            };
            if let Some(reference) = image.strip_prefix("docker://") {
                return Ok(images(vec![reference.to_string()]));
            }
            inside(directory, image).ok_or_else(|| {
                format!("`{repository}/{file}` names `{image}`, outside the action")
            })?
        }
    };
    let Some(text) = fetch(&dockerfile)? else {
        return Err(format!("`{repository}` has no `{dockerfile}` at {commit}"));
    };
    let shown = format!("{repository}/{dockerfile}");
    let references = crate::inputs::dockerfile_references(&text, &shown)
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    Ok(images(references))
}

/// What a composite action's step runs from a server with no pin of its own, for a `run:` in
/// `sh` or `bash` (#926): the strict reader's refusal, when it's a download
/// ([`crate::inputs::download_run`]). Only downloads count; the rest of the step stands.
fn downloads(step: &serde_yaml::Value, inputs: &super::ActionInputs) -> Option<String> {
    let run = filled(step["run"].as_str()?, inputs);
    let shell = step["shell"].as_str().unwrap_or("bash").trim();
    let program = shell.split_whitespace().next().unwrap_or_default();
    let program = program.rsplit('/').next().unwrap_or(program);
    if !matches!(program, "bash" | "sh") {
        return None;
    }
    crate::inputs::download_run(&run)
}

/// `${{ inputs.<name> }}`, spaced any way.
static INPUT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"\$\{\{\s*inputs\.([A-Za-z0-9_-]+)\s*\}\}").expect("a valid regex")
});

/// Versions that name no release of their own: the registry's newest, or none given.
const UNPINNED: [&str; 4] = ["latest", "*", "stable", ""];

/// The action's inputs, by lower-cased name: the step's literal in `with:`, or else the input's
/// literal `default`, when that's a version that names a release. Any other value (`latest`,
/// `*`, `stable`, empty, no default, or an expression) is `None`, a version that may move
/// (#937 review).
fn inputs(metadata: &serde_yaml::Value, given: &super::ActionInputs) -> super::ActionInputs {
    let declared = metadata["inputs"].as_mapping().into_iter().flatten();
    declared
        .filter_map(|(name, input)| {
            let name = name.as_str()?.to_ascii_lowercase();
            let value = match given.get(&name) {
                Some(value) => value.clone(),
                None => match &input["default"] {
                    serde_yaml::Value::String(text) if !text.contains("${{") => Some(text.clone()),
                    serde_yaml::Value::Number(number) => Some(number.to_string()),
                    serde_yaml::Value::Bool(flag) => Some(flag.to_string()),
                    _ => None,
                },
            };
            let pinned = value
                .filter(|value| !UNPINNED.contains(&value.trim().to_ascii_lowercase().as_str()));
            Some((name, pinned))
        })
        .collect()
}

/// `text` with each `${{ inputs.<name> }}` filled in: its value, or `latest` for one that may
/// move, so a package runner given it reads as fetching the registry's newest.
fn filled(text: &str, inputs: &super::ActionInputs) -> String {
    (INPUT.replace_all(text, |found: &regex::Captures| {
        let name = found[1].to_ascii_lowercase();
        inputs
            .get(&name)
            .cloned()
            .flatten()
            .unwrap_or_else(|| "latest".to_string())
    }))
    .into_owned()
}

/// The inputs a composite action's step gives the action it uses: each `with:` value, with the
/// outer action's inputs filled in. One still holding an expression is `None`.
fn nested_given(step: &serde_yaml::Value, inputs: &super::ActionInputs) -> super::ActionInputs {
    let with = step["with"].as_mapping().into_iter().flatten();
    with.filter_map(|(name, value)| {
        let name = name.as_str()?.to_ascii_lowercase();
        let text = match value {
            serde_yaml::Value::String(text) => filled(text, inputs),
            serde_yaml::Value::Number(number) => number.to_string(),
            serde_yaml::Value::Bool(flag) => flag.to_string(),
            _ => return Some((name, None)),
        };
        Some((name, (!text.contains("${{")).then_some(text)))
    })
    .collect()
}

/// What the steps of the composite action whose metadata is `file` in `repository` use: each
/// action from another repository, with its commit and what it runs, and each `docker://` image.
fn composite(
    lookup: &Lookup,
    repository: &str,
    file: &str,
    runs: &serde_yaml::Value,
    inputs: &super::ActionInputs,
    within: &mut Vec<String>,
) -> Result<Vec<Part>, String> {
    let Some(steps) = runs["steps"].as_sequence() else {
        return Err(format!(
            "`{repository}/{file}` is a composite action with no steps"
        ));
    };
    let mut parts = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        if let Some(entry) = downloads(step, inputs) {
            let name = (step["name"].as_str()).map_or(String::new(), |name| format!(" (`{name}`)"));
            return Err(format!(
                "`{repository}/{file}` step {}{name} runs {entry}: a remote action is hashed by its commit, which doesn't pin what it downloads",
                index + 1
            ));
        }
        let Some(uses) = step["uses"].as_str() else {
            continue;
        };
        let uses = uses.trim();
        if uses.contains("${{") {
            return Err(format!(
                "`{repository}/{file}` uses `{uses}`, an expression cigen can't resolve"
            ));
        }
        if let Some(reference) = uses.strip_prefix("docker://") {
            parts.extend(images(vec![reference.to_string()]));
            continue;
        }
        // The runner reads a composite action's `./path` from the caller's workspace, not the
        // action's repository, so no file of this commit says what it runs.
        if uses.starts_with('.') || uses.starts_with('/') {
            return Err(format!(
                "`{repository}/{file}` uses `{uses}`, which the runner reads from the calling workflow's workspace"
            ));
        }
        let Some((nested, directory, reference)) = parse(uses) else {
            return Err(format!(
                "`{repository}/{file}` uses `{uses}`, a form cigen doesn't know"
            ));
        };
        let commit = lookup
            .commit(&nested, reference)
            .map_err(|why| format!("`{repository}/{file}` uses `{uses}`: {why}"))?;
        parts.push(Part::Action {
            uses: uses.to_string(),
            commit: commit.clone(),
        });
        if let Some(commit) = commit {
            let given = nested_given(step, inputs);
            parts.extend(walk(lookup, &nested, &commit, &directory, &given, within)?);
        }
    }
    Ok(parts)
}

/// `references` as parts to look up, but for those pinned by digest, which are exact.
fn images(references: Vec<String>) -> Vec<Part> {
    (references.into_iter())
        .filter(|reference| !matches!(image::ImageRef::parse(reference), Ok(None)))
        .map(Part::Image)
        .collect()
}

/// `path` (`./Dockerfile`, `docker/Dockerfile`) in the action's `directory`, or `None` when it
/// leaves the repository.
fn inside(directory: &str, path: &str) -> Option<String> {
    let mut parts: Vec<&str> = directory
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    if path.starts_with('/') {
        return None;
    }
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

#[cfg(test)]
mod tests {
    use super::inside;

    #[test]
    fn a_dockerfile_path_stays_in_the_repository() {
        assert_eq!(inside("", "Dockerfile").as_deref(), Some("Dockerfile"));
        assert_eq!(inside("", "./Dockerfile").as_deref(), Some("Dockerfile"));
        assert_eq!(
            inside("a/b", "../Dockerfile").as_deref(),
            Some("a/Dockerfile")
        );
        assert_eq!(inside("a", "../../Dockerfile"), None);
        assert_eq!(inside("", "../Dockerfile"), None);
        assert_eq!(inside("a", "/etc/Dockerfile"), None);
    }
}
