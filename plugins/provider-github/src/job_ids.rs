//! GitHub refuses a whole workflow file over one job id it can't take: one of 100 characters or
//! more, one with a character other than a letter, a digit, `-` or `_`, or one that doesn't start
//! with a letter or `_`. No job runs then, and the error shows only on the run's page. cigen
//! shortens a matrix instance's id that's too long (`cigen::orchestrator::job_names::fit`, #1100),
//! but a job's own name and the jobs cigen names after another (`cigen_skipped_<job>`) aren't
//! shortened. So every id written is checked here, and generate fails on one GitHub would refuse.

use anyhow::{Result, bail};
use serde_yaml::Mapping;

/// The longest job id GitHub takes.
const LONGEST: usize = 99;

/// Fails, naming the job, when `jobs` holds an id GitHub would refuse.
pub(crate) fn check(workflow: &str, jobs: &Mapping) -> Result<()> {
    for id in jobs.keys().filter_map(|key| key.as_str()) {
        if id.len() > LONGEST {
            bail!(
                "workflow `{workflow}`: the job id `{id}` is {} characters long, and GitHub refuses \
                 a workflow with a job id of 100 characters or more. Give the job a shorter name, \
                 or set `job_name_suffix` in its matrix",
                id.len()
            );
        }
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if !id.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            || !id.chars().all(allowed)
        {
            bail!(
                "workflow `{workflow}`: GitHub refuses the job id `{id}`. A job id may hold only \
                 letters, digits, `-` and `_`, and must start with a letter or `_`"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::check;
    use serde_yaml::{Mapping, Value};

    fn jobs(ids: &[&str]) -> Mapping {
        ids.iter()
            .map(|id| (Value::String((*id).into()), Value::Mapping(Mapping::new())))
            .collect()
    }

    #[test]
    fn an_id_github_takes_passes() {
        let longest = "a".repeat(99);
        assert!(check("ci", &jobs(&["build", "cigen_plan", "_x-1", &longest])).is_ok());
    }

    #[test]
    fn an_id_github_refuses_fails_and_is_named() {
        let long = format!("cigen_skipped_{}", "a".repeat(86));
        let error = check("ci", &jobs(&["build", &long]))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(&long) && error.contains("100 characters"),
            "{error}"
        );
        for id in ["9lives", "build.1", "-x"] {
            let error = check("ci", &jobs(&[id])).unwrap_err().to_string();
            assert!(error.contains(&format!("`{id}`")), "{error}");
        }
    }
}
