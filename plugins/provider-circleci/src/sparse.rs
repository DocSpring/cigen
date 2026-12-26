//! A sparse setup checkout (`planner: { checkout: sparse }`): the setup job checks out only what
//! it reads from disk (the config's folder, `.cigen/` and `.circleci/`, with every file at the
//! root, in cone mode) as a blobless partial clone. cigen reads every other file it hashes from
//! git as the commit has it, fetching its blob over the remote the checkout used, with the
//! credentials that checkout had, so the hashes are a full checkout's. Every other job's
//! checkout, the recorder's included, stays whole.
//!
//! The setup job prepares the repository first (`git init`, the remote marked as a promisor of
//! blobless objects, the sparse set), then runs the usual shallow checkout command, which finds
//! the repository there and fetches into it with `--filter=blob:none` added: the command every
//! job shares is unchanged, so a config without the setting is too.
//!
//! The shallow checkout command prepares SSH (`crate::ssh`: the published host keys and the
//! checkout key) and sets the repository's `core.sshCommand`, so the checkout and every blob
//! cigen fetches later use it.

use crate::job::build_checkout_invocation;
use crate::options::CheckoutConfig;
use crate::yaml::run_step;
use serde_yaml::Value;
use std::collections::BTreeSet;

/// The shallow checkout command's own default fetch options (`shallow_checkout.yml`).
const DEFAULT_FETCH: &str = "--depth 10";

/// The folders a sparse setup checkout holds, beside the root's files: the config's folder,
/// `.cigen/` (both in the project, `base_dir`), `.circleci/`, where the continuation reads the
/// generated config, and the folders the plan reads to fill in built images' tags (`reads`,
/// from the project).
pub(crate) fn sparse_set(config_file: &str, base_dir: &str, reads: &[String]) -> Vec<String> {
    let in_project = |path: &str| match base_dir.trim_matches('/') {
        "" | "." => path.to_string(),
        base => format!("{base}/{path}"),
    };
    let config = config_file.trim_matches('/');
    let is_file = config.ends_with(".yml") || config.ends_with(".yaml");
    let folder = if is_file {
        config.rsplit_once('/').map(|(folder, _)| folder)
    } else {
        Some(config)
    };
    let mut set = BTreeSet::new();
    if let Some(folder) = folder.filter(|folder| !folder.is_empty() && *folder != ".") {
        set.insert(in_project(folder));
    }
    set.insert(in_project(".cigen"));
    set.insert(in_project(".circleci"));
    set.insert(".circleci".to_string());
    for folder in reads {
        set.insert(in_project(folder));
    }
    set.into_iter().collect()
}

/// The setup job's checkout steps for the sparse `set`: the preparing step, then the shallow
/// checkout command with the blobless filter added to its fetch options.
pub(crate) fn checkout_steps(checkout: &CheckoutConfig, set: &[String]) -> Vec<Value> {
    let mut shallow = checkout.clone();
    shallow.shallow = true;
    let fetch = checkout.fetch_options.as_deref().unwrap_or(DEFAULT_FETCH);
    // A project's own `--filter` stands: the clone's filter is `partialclonefilter`'s either way.
    let fetch = if fetch
        .split_whitespace()
        .any(|word| word.starts_with("--filter"))
    {
        fetch.trim().to_string()
    } else {
        format!("{fetch} --filter=blob:none").trim().to_string()
    };
    shallow.fetch_options = Some(fetch);
    vec![prepare_step(set), build_checkout_invocation(&shallow)]
}

/// Makes the working directory a repository whose `origin` is the project's, blobless, and
/// sparse: what the shallow checkout then fetches and checks out into, writing the SSH host keys
/// and the checkout key first.
fn prepare_step(set: &[String]) -> Value {
    // Each folder is a project path cigen built (letters, digits, `.`, `_`, `-`, `/`), quoted for
    // the shell all the same.
    let folders: Vec<String> = set
        .iter()
        .map(|folder| format!("'{}'", folder.replace('\'', "'\\''")))
        .collect();
    let command = format!(
        r#"set -eu
if [ -z "${{CIRCLE_REPOSITORY_URL:-}}" ]; then
  echo "ERROR: CIRCLE_REPOSITORY_URL isn't set, so the sparse checkout has no remote" >&2
  exit 1
fi
if [ -e .git ] || [ -n "$(ls -A . 2>/dev/null)" ]; then
  echo "ERROR: the working directory isn't empty, so the sparse checkout can't start a repository in it" >&2
  exit 1
fi
git init --quiet
git remote add origin "$CIRCLE_REPOSITORY_URL"
# A blobless partial clone: cigen fetches the blob of each file outside the sparse set it hashes.
git config remote.origin.promisor true
git config remote.origin.partialclonefilter blob:none
git sparse-checkout set --cone {}
echo "Sparse checkout of: {}""#,
        folders.join(" "),
        set.join(", ")
    );
    run_step("Prepare a sparse checkout", &command, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_set_is_the_config_folder_cigen_and_circleci() {
        assert_eq!(
            sparse_set(".cigen/config.yml", ".", &[]),
            [".cigen", ".circleci"]
        );
        assert_eq!(
            sparse_set("ci/cigen.yml", "app", &[]),
            [".circleci", "app/.cigen", "app/.circleci", "app/ci"]
        );
        assert_eq!(sparse_set("cigen.yml", "", &[]), [".cigen", ".circleci"]);
        // The folders the plan reads to fill in built images' tags, in the project.
        assert_eq!(
            sparse_set(".cigen/config.yml", "app", &["scripts/docker".into()]),
            [
                ".circleci",
                "app/.cigen",
                "app/.circleci",
                "app/scripts/docker"
            ]
        );
    }

    #[test]
    fn the_fetch_is_blobless_and_keeps_the_projects_options() {
        let steps = checkout_steps(&CheckoutConfig::default(), &[".cigen".into()]);
        let text = serde_yaml::to_string(&steps).unwrap();
        assert!(
            text.contains("fetch_options: --depth 10 --filter=blob:none"),
            "{text}"
        );
        assert!(
            text.contains("git sparse-checkout set --cone '.cigen'"),
            "{text}"
        );
        let own = CheckoutConfig {
            fetch_options: Some("--depth 1".into()),
            keyscan_github: true,
            ..Default::default()
        };
        let text = serde_yaml::to_string(&checkout_steps(&own, &[".cigen".into()])).unwrap();
        assert!(
            text.contains("fetch_options: --depth 1 --filter=blob:none"),
            "{text}"
        );
        assert!(text.contains("keyscan_github: true"), "{text}");
    }

    #[test]
    fn a_projects_own_filter_stands() {
        let own = CheckoutConfig {
            fetch_options: Some("--depth 5 --filter=tree:0".into()),
            ..Default::default()
        };
        let text = serde_yaml::to_string(&checkout_steps(&own, &[".cigen".into()])).unwrap();
        assert!(
            text.contains("fetch_options: --depth 5 --filter=tree:0\n"),
            "{text}"
        );
        assert!(!text.contains("blob:none --"), "{text}");
    }

    /// The shallow checkout command every job shares, as the config defines it.
    fn shallow_script() -> String {
        let commands = crate::commands::default_commands().unwrap();
        commands["cigen_shallow_checkout"]["steps"][0]["run"]["command"]
            .as_str()
            .unwrap()
            .to_string()
    }

    /// The shallow checkout (every job's, and a sparse setup checkout's) prepares SSH and fetches
    /// with its command.
    #[test]
    fn the_shallow_checkout_prepares_ssh_before_it_fetches() {
        let command = shallow_script();
        crate::ssh::assert_prepared(&command);
        assert!(!command.contains("CIGEN_SSH_SETUP"), "{command}");
        // Scanning stays opt-in.
        assert!(
            command.contains(r#"if [ "$KEYSCAN_GITHUB" = "true" ]; then"#),
            "{command}"
        );
        let prepared = command
            .find(r#"CIGEN_SSH="ssh -o BatchMode=yes -o StrictHostKeyChecking=yes""#)
            .unwrap();
        let remote = command
            .find(r#"git remote add origin "$REPO_URL""#)
            .unwrap();
        let set = command
            .find(r#"git config core.sshCommand "$CIGEN_SSH""#)
            .unwrap();
        let fetch = command.find("git fetch").unwrap();
        assert!(
            prepared < remote && remote < set && set < fetch,
            "{command}"
        );
    }

    /// The sparse checkout's preparing step leaves SSH to the shallow checkout after it, which
    /// would otherwise replace its `core.sshCommand`.
    #[test]
    fn the_prepare_step_leaves_ssh_to_the_checkout() {
        let steps = checkout_steps(&CheckoutConfig::default(), &[".cigen".into()]);
        let command = steps[0]["run"]["command"].as_str().unwrap();
        for word in ["known_hosts", "CHECKOUT_KEY", "sshCommand"] {
            assert!(!command.contains(word), "{word}: {command}");
        }
        assert!(steps[1]["cigen_shallow_checkout"].is_mapping());
    }
}
