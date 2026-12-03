//! Finding a workflow's own settings (`on:`, `permissions`, `concurrency` and the rest) in a
//! split config. They may live in `workflows/<name>.yml` or `workflows/<name>/config.yml`, but
//! not both: two sources would make one silently win.

use crate::schema::WorkflowConfig;
use anyhow::{Context, Result, bail};
use serde_yaml::Value;
use std::fs;
use std::path::{Path, PathBuf};

pub fn load(workflows_dir: &Path, name: &str) -> Result<WorkflowConfig> {
    let candidates = [
        workflows_dir.join(name).join("config.yml"),
        workflows_dir.join(name).join("config.yaml"),
        workflows_dir.join(format!("{name}.yml")),
        workflows_dir.join(format!("{name}.yaml")),
    ];
    let found: Vec<&PathBuf> = candidates.iter().filter(|path| path.is_file()).collect();
    match found.as_slice() {
        [] => Ok(WorkflowConfig::default()),
        [path] => {
            let contents = fs::read_to_string(path)
                .with_context(|| format!("Failed to read {}", path.display()))?;
            let value: Value = serde_yaml::from_str(&contents)
                .with_context(|| format!("Failed to parse {}", path.display()))?;
            WorkflowConfig::from_value(value)
                .with_context(|| format!("Invalid workflow config in {}", path.display()))
        }
        [first, second, ..] => bail!(
            "Workflow `{name}` is configured in both {} and {}. Keep one of them.",
            first.display(),
            second.display()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::load;
    use std::fs;

    #[test]
    fn reads_settings_from_a_file_beside_the_jobs_directory() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("release/jobs")).unwrap();
        fs::write(
            dir.path().join("release.yml"),
            "on:\n  workflow_dispatch: {}\n",
        )
        .unwrap();

        let config = load(dir.path(), "release").unwrap();
        let raw = serde_yaml::to_string(&config.raw).unwrap();
        assert!(raw.contains("workflow_dispatch"), "{raw}");
    }

    #[test]
    fn refuses_settings_in_two_places() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("release")).unwrap();
        fs::write(dir.path().join("release.yml"), "on: push\n").unwrap();
        fs::write(dir.path().join("release/config.yml"), "on: push\n").unwrap();

        let error = load(dir.path(), "release").unwrap_err().to_string();
        assert!(error.contains("configured in both"), "{error}");
    }
}
