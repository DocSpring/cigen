//! The job graph the CircleCI provider generates beside the config (`.circleci/graph.yml`), which
//! the setup job's plan reads with `--graph` rather than taking each edge as a flag: a step's
//! command is one argument to bash, which Linux caps at 128 KiB.

use anyhow::{Context, Result, bail};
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

/// The graph in `file`, which must have the SHA-256 `expected` after cigen's header (the leading
/// comment lines) when given. One cigen can't read, or that doesn't match, fails the plan, so the
/// setup job continues with every job: a graph older than the config could hold back a need
/// whose outputs a job now restores.
pub fn read(file: &Path, expected: Option<&str>) -> Result<Graph> {
    let text = std::fs::read_to_string(file)
        .with_context(|| format!("reading the job graph {}", file.display()))?;
    if let Some(expected) = expected {
        let found = cigen::generated::sha256_hex(body(&text));
        if !found.eq_ignore_ascii_case(expected) {
            bail!(
                "the job graph {} isn't the one the config was generated with (its SHA-256 is {found}, not {expected}): regenerate with `cigen generate` and commit every file it writes",
                file.display()
            );
        }
    }
    serde_yaml::from_str(&text).with_context(|| format!("reading the job graph {}", file.display()))
}

/// `text` after its leading comment lines: what the provider wrote, without cigen's header.
fn body(text: &str) -> &str {
    let mut rest = text;
    while rest.starts_with('#') {
        rest = rest.split_once('\n').map_or("", |(_, after)| after);
    }
    rest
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
        let graph = read(&file, None).unwrap();
        assert_eq!(graph.after, ["test=lint"]);
        assert_eq!(graph.restores, ["test=build"]);
        assert!(graph.forms.is_empty() && graph.when_placed.is_empty());
        std::fs::write(&file, "edges: []\n").unwrap();
        assert!(read(&file, None).is_err());
        assert!(read(&dir.path().join("missing.yml"), None).is_err());
    }

    /// The digest is of what follows the header, so a header naming another config or command
    /// still matches, and any change below it doesn't.
    #[test]
    fn a_graph_must_match_its_digest() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("graph.yml");
        let body = "after:\n- test=lint\n";
        let digest = cigen::generated::sha256_hex(body);
        std::fs::write(&file, format!("# DO NOT EDIT\n# Source: .cigen\n#\n{body}")).unwrap();
        assert_eq!(read(&file, Some(&digest)).unwrap().after, ["test=lint"]);
        std::fs::write(&file, body).unwrap();
        assert!(read(&file, Some(&digest)).is_ok());
        std::fs::write(&file, "after:\n- test=build\n").unwrap();
        let error = format!("{:#}", read(&file, Some(&digest)).unwrap_err());
        assert!(
            error.contains("isn't the one the config was generated with"),
            "{error}"
        );
        std::fs::write(&file, format!("{body}- deploy=test\n")).unwrap();
        assert!(read(&file, Some(&digest)).is_err());
    }
}
