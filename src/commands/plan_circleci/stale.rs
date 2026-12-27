//! Checks that the jobs `cigen flags` lists as waiting for a flag (`gated`, read from `.cigen/`)
//! are the jobs the generated `main.yml` gates. A `main.yml` not regenerated after a gated job
//! was renamed or added would otherwise run that job on any commit: `off` would name a job it
//! doesn't have, so the plan would leave nothing out.

use super::entries::workflows;
use super::{gates, recorders};
use anyhow::{Context, Result, bail};
use serde_yaml::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// Refuses `main` (its text) when `gated` names a job it doesn't run, or, with `ungated` (the
/// text of `ungated.yml` beside it), when the jobs `main` runs and `ungated` doesn't aren't
/// exactly `gated`, less the approval jobs `ungated` holds: it holds every gated approval a job
/// it runs waits for (#1072).
pub(super) fn check(
    main: &Path,
    text: &str,
    gated: &BTreeSet<String>,
    ungated: Option<&str>,
) -> Result<()> {
    let fix = "the generated files are older than `.cigen/`: run `cigen generate` and commit them";
    let runs = jobs(text).with_context(|| format!("reading {}", main.display()))?;
    let missing: Vec<&str> = gated.difference(&runs).map(String::as_str).collect();
    if !missing.is_empty() {
        bail!(
            "{} has no job {}, which waits for a commit flag in the config, so {fix}",
            main.display(),
            missing.join(", ")
        );
    }
    let Some(ungated) = ungated else {
        return Ok(());
    };
    let kept = jobs(ungated).context("reading ungated.yml")?;
    let held = approvals(ungated).context("reading ungated.yml")?;
    let left_out: BTreeSet<String> = runs.difference(&kept).cloned().collect();
    let expected: BTreeSet<String> = gated.difference(&held).cloned().collect();
    if left_out != expected {
        let show = |names: &BTreeSet<String>| match names.is_empty() {
            true => "none".to_string(),
            false => names.iter().cloned().collect::<Vec<_>>().join(", "),
        };
        bail!(
            "ungated.yml leaves out {} of {}, but the config's jobs waiting for a commit flag are {}, so {fix}",
            show(&left_out),
            main.display(),
            show(gated)
        );
    }
    Ok(())
}

/// The approval jobs `text`'s workflows hold.
fn approvals(text: &str) -> Result<BTreeSet<String>> {
    let mut root: Value = serde_yaml::from_str(text).context("parsing the config")?;
    root.apply_merge().context("applying `<<` merge keys")?;
    Ok(workflows(&root)?
        .iter()
        .flat_map(|(_, entries)| entries.iter())
        .filter(|entry| entry.is_approval())
        .map(|entry| entry.name.clone())
        .collect())
}

/// The jobs `text`'s workflows run, other than gates and recorders.
fn jobs(text: &str) -> Result<BTreeSet<String>> {
    let mut root: Value = serde_yaml::from_str(text).context("parsing the config")?;
    root.apply_merge().context("applying `<<` merge keys")?;
    let gates = gates(&root);
    let recorders = recorders(&root);
    Ok(workflows(&root)?
        .iter()
        .flat_map(|(_, entries)| entries.iter().map(|entry| entry.name.clone()))
        .filter(|name| !gates.contains(name) && !recorders.contains_key(name))
        .collect())
}
