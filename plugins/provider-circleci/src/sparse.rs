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

use crate::job::build_checkout_invocation;
use crate::options::CheckoutConfig;
use crate::yaml::run_step;
use serde_yaml::Value;
use std::collections::BTreeSet;

/// The shallow checkout command's own default fetch options (`shallow_checkout.yml`).
const DEFAULT_FETCH: &str = "--depth 10";

/// The folders a sparse setup checkout holds, beside the root's files: the config's folder,
/// `.cigen/` (both in the project, `base_dir`), and `.circleci/`, where the continuation reads the
/// generated config.
pub(crate) fn sparse_set(config_file: &str, base_dir: &str) -> Vec<String> {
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
    set.into_iter().collect()
}

/// The setup job's checkout steps for the sparse `set`: the preparing step, then the shallow
/// checkout command with the blobless filter added to its fetch options.
pub(crate) fn checkout_steps(checkout: &CheckoutConfig, set: &[String]) -> Vec<Value> {
    let mut shallow = checkout.clone();
    shallow.shallow = true;
    let fetch = checkout.fetch_options.as_deref().unwrap_or(DEFAULT_FETCH);
    shallow.fetch_options = Some(format!("{fetch} --filter=blob:none").trim().to_string());
    vec![prepare_step(set), build_checkout_invocation(&shallow)]
}

/// Makes the working directory a repository whose `origin` is the project's, blobless, and
/// sparse: what the shallow checkout then fetches and checks out into.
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
            sparse_set(".cigen/config.yml", "."),
            [".cigen", ".circleci"]
        );
        assert_eq!(
            sparse_set("ci/cigen.yml", "app"),
            [".circleci", "app/.cigen", "app/.circleci", "app/ci"]
        );
        assert_eq!(sparse_set("cigen.yml", ""), [".cigen", ".circleci"]);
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
}
