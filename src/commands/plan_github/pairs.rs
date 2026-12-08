//! The `<name>=<value>` flags `cigen plan --github-decide` takes.

use anyhow::{Context, Result};

/// `--<flag> <name>=<value>` flags that give each name one value (`--hash`, `--hit`,
/// `--always`), so a repeated name is refused.
pub(super) fn pairs(values: &[String], flag: &str) -> Result<Vec<(String, String)>> {
    let mut seen = std::collections::BTreeSet::new();
    values
        .iter()
        .map(|pair| {
            let (name, value) = pair
                .split_once('=')
                .with_context(|| format!("`--{flag} {pair}` should be `<name>=<value>`"))?;
            anyhow::ensure!(seen.insert(name), "`--{flag}` names `{name}` twice");
            Ok((name.to_string(), value.to_string()))
        })
        .collect()
}

/// `--<flag> <job>=<need>` (`--needs`, `--after`, `--restores`), one per edge of the job graph:
/// a job with several needs is named once for each, so unlike `pairs` a name may repeat (and an
/// edge given twice is the same edge).
pub(super) fn edges(values: &[String], flag: &str) -> Result<Vec<(String, String)>> {
    let shape = match flag {
        "after" => "<job>=<a job in its after>",
        "restores" => "<job>=<a need whose artifacts it restores>",
        _ => "<job>=<a job it needs>",
    };
    values
        .iter()
        .map(|pair| {
            let (job, need) = pair
                .split_once('=')
                // Job names hold no `=`, so `c=a=b` is a mistake, not an edge to `a=b`.
                .filter(|(job, need)| !job.is_empty() && !need.is_empty() && !need.contains('='))
                .with_context(|| format!("`--{flag} {pair}` should be `{shape}`"))?;
            Ok((job.to_string(), need.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::edges;

    #[test]
    fn a_malformed_edge_names_its_own_flag() {
        let error = edges(&["test".into()], "restores").unwrap_err().to_string();
        assert_eq!(
            error,
            "`--restores test` should be `<job>=<a need whose artifacts it restores>`"
        );
    }

    #[test]
    fn edges_keeps_every_edge_of_a_job_with_several_needs() {
        let args = ["c=a", "c=b", "d=c", "c=b"].map(String::from);
        let pairs = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            list.iter()
                .map(|(job, need)| (job.to_string(), need.to_string()))
                .collect()
        };
        assert_eq!(
            edges(&args, "needs").unwrap(),
            pairs(&[("c", "a"), ("c", "b"), ("d", "c"), ("c", "b")])
        );
    }
}
