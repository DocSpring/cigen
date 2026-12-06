//! Every action cigen writes into a generated workflow is pinned to a full commit SHA, with its
//! release tag beside it (#32). A `uses:` the config wrote itself stays as written, so a `uses:`
//! in a committed fixture workflow that isn't a SHA must appear in that fixture's own config.

mod support;

use std::path::Path;

fn files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn pinned(uses: &str) -> bool {
    uses.rsplit_once('@')
        .is_some_and(|(_, sha)| sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit()))
}

#[test]
fn every_action_cigen_writes_is_pinned_with_its_tag() {
    let root = support::repo_root().join("integration_tests");
    let mut checked = 0;
    for fixture in std::fs::read_dir(&root).unwrap() {
        let fixture = fixture.unwrap().path();
        let workflows = fixture.join(".github/workflows");
        if !workflows.is_dir() {
            continue;
        }
        let mut config = String::new();
        let mut sources = Vec::new();
        for path in [fixture.join("cigen.yml"), fixture.join(".cigen")] {
            if path.is_dir() {
                files(&path, &mut sources);
            } else if path.is_file() {
                sources.push(path);
            }
        }
        for source in sources {
            config.push_str(&std::fs::read_to_string(source).unwrap_or_default());
        }
        let mut generated = Vec::new();
        files(&workflows, &mut generated);
        for workflow in generated {
            let text = std::fs::read_to_string(&workflow).unwrap();
            for line in text.lines() {
                let Some(rest) = line
                    .trim_start()
                    .trim_start_matches("- ")
                    .strip_prefix("uses: ")
                else {
                    continue;
                };
                let (uses, comment) = match rest.split_once(" # ") {
                    Some((uses, tag)) => (uses, Some(tag)),
                    None => (rest, None),
                };
                if uses.starts_with("./") || uses.starts_with("docker://") {
                    continue;
                }
                checked += 1;
                if let Some(tag) = cigen::actions::tag_of(uses) {
                    assert_eq!(comment, Some(tag), "{}: {line}", workflow.display());
                } else {
                    assert!(
                        pinned(uses) || config.contains(uses),
                        "{}: cigen wrote `{uses}`, which isn't pinned to a commit",
                        workflow.display()
                    );
                }
            }
        }
    }
    assert!(checked > 0);
}
