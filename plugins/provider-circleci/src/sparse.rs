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
//! CircleCI's built-in checkout writes the SSH host keys of GitHub and Bitbucket and the project's
//! checkout key (`$CHECKOUT_KEY`); a custom checkout must do both itself. The preparing step writes
//! the published host keys of github.com, bitbucket.org and gitlab.com (`known_hosts`, with its
//! sources) and, when `$CHECKOUT_KEY` is set, the key, which the repository's `core.sshCommand`
//! names, so the checkout and every blob cigen fetches later use it.

use crate::job::build_checkout_invocation;
use crate::options::CheckoutConfig;
use crate::yaml::run_step;
use serde_yaml::Value;
use std::collections::BTreeSet;

/// The shallow checkout command's own default fetch options (`shallow_checkout.yml`).
const DEFAULT_FETCH: &str = "--depth 10";

/// The published SSH host keys of github.com, bitbucket.org and gitlab.com, with their sources.
const KNOWN_HOSTS: &str = include_str!("known_hosts");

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
/// sparse, with the SSH host keys and checkout key CircleCI's own checkout would write: what the
/// shallow checkout then fetches and checks out into.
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
# What CircleCI's built-in checkout writes: the hosts' SSH keys, and the project's checkout key.
mkdir -p ~/.ssh
chmod 700 ~/.ssh
cat >> ~/.ssh/known_hosts \<<'CIGEN_KNOWN_HOSTS'
{}CIGEN_KNOWN_HOSTS
chmod 600 ~/.ssh/known_hosts
git init --quiet
if [ -n "${{CHECKOUT_KEY:-}}" ]; then
  key="$HOME/.ssh/id_cigen_checkout"
  (umask 077; printf '%s\n' "$CHECKOUT_KEY" > "$key")
  # Only this key, and only the hosts known above, whatever the image's ssh_config says.
  git config core.sshCommand "ssh -i '$key' -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes"
elif ! ssh-add -l >/dev/null 2>&1; then
  # CircleCI may load the checkout key into the job's SSH agent instead, which ssh uses.
  case "$CIRCLE_REPOSITORY_URL" in
    git@*|ssh://*)
      echo "WARNING: \$CHECKOUT_KEY isn't set and the SSH agent holds no key, so an SSH checkout of $CIRCLE_REPOSITORY_URL may fail: check the project has a checkout key (Project Settings, SSH Keys), or add one with add_ssh_keys" >&2
      ;;
  esac
fi
git remote add origin "$CIRCLE_REPOSITORY_URL"
# A blobless partial clone: cigen fetches the blob of each file outside the sparse set it hashes.
git config remote.origin.promisor true
git config remote.origin.partialclonefilter blob:none
git sparse-checkout set --cone {}
echo "Sparse checkout of: {}""#,
        KNOWN_HOSTS,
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

    #[test]
    fn the_prepare_step_writes_host_keys_and_the_checkout_key() {
        let steps = checkout_steps(&CheckoutConfig::default(), &[".cigen".into()]);
        let command = steps[0]["run"]["command"].as_str().unwrap();
        for host in ["github.com", "bitbucket.org", "gitlab.com"] {
            for kind in ["ssh-ed25519", "ecdsa-sha2-nistp256", "ssh-rsa"] {
                assert!(
                    command.contains(&format!("\n{host} {kind} AAAA")),
                    "{host} {kind}: {command}"
                );
            }
        }
        assert!(
            // `\<<`, CircleCI's escape for a literal `<<`.
            command.contains(r"cat >> ~/.ssh/known_hosts \<<'CIGEN_KNOWN_HOSTS'"),
            "{command}"
        );
        assert!(command.contains("\nCIGEN_KNOWN_HOSTS\n"), "{command}");
        // The key only when CircleCI gives one, named by the repository's config, after `git
        // init` and before the remote is used.
        let init = command.find("git init --quiet").unwrap();
        let key = command
            .find(r#"if [ -n "${CHECKOUT_KEY:-}" ]; then"#)
            .unwrap();
        let remote = command.find("git remote add origin").unwrap();
        assert!(init < key && key < remote, "{command}");
        // With no key, no key in the SSH agent and an SSH remote, the step names the missing key
        // first. A key in the agent (where CircleCI may load the checkout key) gives no warning.
        let agent = command
            .find("elif ! ssh-add -l >/dev/null 2>&1; then")
            .unwrap();
        let warning = command.find("$CHECKOUT_KEY isn't set").unwrap();
        assert!(
            key < agent && agent < warning && warning < remote,
            "{command}"
        );
        assert!(command.contains("git@*|ssh://*)"), "{command}");
        assert!(
            command.contains(
                r#"git config core.sshCommand "ssh -i '$key' -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes""#
            ),
            "{command}"
        );
    }

    /// Nine keys, three for each host, and nothing else but the sources' comments.
    #[test]
    fn known_hosts_holds_only_the_published_keys() {
        let keys: Vec<&str> = KNOWN_HOSTS
            .lines()
            .filter(|line| !line.starts_with('#'))
            .collect();
        assert_eq!(keys.len(), 9, "{KNOWN_HOSTS}");
        for line in keys {
            let fields: Vec<&str> = line.split(' ').collect();
            assert_eq!(fields.len(), 3, "{line}");
            assert!(
                ["github.com", "bitbucket.org", "gitlab.com"].contains(&fields[0]),
                "{line}"
            );
        }
        assert!(KNOWN_HOSTS.ends_with('\n'));
    }
}
