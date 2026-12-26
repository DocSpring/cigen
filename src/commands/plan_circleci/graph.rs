//! The job graph the CircleCI provider generates beside the config (`.circleci/graph.yml`), which
//! the setup job's plan reads with `--graph` rather than taking each edge as a flag: a step's
//! command is one argument to bash, which Linux caps at 128 KiB.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::Path;

/// Each list as the flag of the same name takes it.
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    /// `<job>=<a job in its after>` (`--after`)
    #[serde(default)]
    pub after: Vec<String>,
    /// `<job>=<a need whose outputs it restores>` (`--restores`)
    #[serde(default)]
    pub restores: Vec<String>,
    /// `<job>=<placement>[@<digest>]:<requires>` (`--form`)
    #[serde(default)]
    pub forms: Vec<String>,
    /// `<job>=<placement>,...` (`--when-placed`)
    #[serde(default)]
    pub when_placed: Vec<String>,
}

/// The graph in `file`. One cigen can't read fails the plan, so the setup job continues with
/// every job.
pub fn read(file: &Path) -> Result<Graph> {
    let text = std::fs::read_to_string(file)
        .with_context(|| format!("reading the job graph {}", file.display()))?;
    serde_yaml::from_str(&text).with_context(|| format!("reading the job graph {}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_each_list_and_refuses_an_unknown_key() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("graph.yml");
        std::fs::write(
            &file,
            "# a header\nafter:\n- test=lint\nrestores:\n- test=build\n",
        )
        .unwrap();
        let graph = read(&file).unwrap();
        assert_eq!(graph.after, ["test=lint"]);
        assert_eq!(graph.restores, ["test=build"]);
        assert!(graph.forms.is_empty() && graph.when_placed.is_empty());
        std::fs::write(&file, "edges: []\n").unwrap();
        assert!(read(&file).is_err());
        assert!(read(&dir.path().join("missing.yml")).is_err());
    }
}
