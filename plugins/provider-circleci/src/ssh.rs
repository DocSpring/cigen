//! The SSH preparation every checkout cigen generates on CircleCI runs before its first fetch:
//! the shallow checkout command (which a sparse setup checkout runs too) and a local clone's
//! Prepare. CircleCI's built-in checkout writes the SSH host keys of GitHub and Bitbucket and the
//! project's checkout key (`$CHECKOUT_KEY`); a custom checkout must do both itself. A docker
//! executor knows no hosts, so without them ssh waits at "can't be established (yes/no)?" until
//! the step times out.
//!
//! The script writes the published host keys of github.com, bitbucket.org and gitlab.com
//! (`known_hosts`, with its sources), pinned rather than scanned, and the checkout key when
//! CircleCI gives one, then sets `CIGEN_SSH`: the ssh command each fetch uses, in batch mode, so
//! an unknown host or a missing key fails at once, and with strict host key checking whatever the
//! image's ssh_config says, so an unknown or changed key is refused. Scanning a host (`keyscan_*`) stays opt-in.

/// The published SSH host keys of github.com, bitbucket.org and gitlab.com, with their sources.
pub(crate) const KNOWN_HOSTS: &str = include_str!("known_hosts");

/// The preparation, as shell lines: after it, `$CIGEN_SSH` is the ssh command to fetch with.
/// It never exits, so a caller that gives up on problems (a local clone's Prepare) can run it.
pub(crate) fn setup() -> String {
    let keys: Vec<&str> = (KNOWN_HOSTS.lines())
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .collect();
    // Single-quoted for the shell, and no `<<`, which CircleCI would read as a parameter.
    assert!(
        keys.iter()
            .all(|key| !key.contains('\'') && !key.contains("<<")),
        "a host key can't be single-quoted"
    );
    format!(
        r#"# What CircleCI's built-in checkout writes: the hosts' published SSH keys (pinned, never
# scanned), and the project's checkout key.
mkdir -p ~/.ssh
chmod 700 ~/.ssh
printf '%s\n' '{}' >> ~/.ssh/known_hosts
chmod 600 ~/.ssh/known_hosts
# Batch mode: an unknown host or a missing key fails the fetch at once, where ssh would otherwise
# wait at a prompt until the step times out. Strict host key checking whatever the image's
# ssh_config says (`no` or `accept-new` would take an unknown or changed key): the known hosts
# are the keys above, the image's own and any scanned.
CIGEN_SSH="ssh -o BatchMode=yes -o StrictHostKeyChecking=yes"
if [ -n "${{CHECKOUT_KEY:-}}" ]; then
  cigen_key="$HOME/.ssh/id_cigen_checkout"
  (umask 077; printf '%s\n' "$CHECKOUT_KEY" > "$cigen_key")
  # Only this key, whatever the image's ssh_config says.
  CIGEN_SSH="$CIGEN_SSH -i '$cigen_key' -o IdentitiesOnly=yes"
elif ! ssh-add -l >/dev/null 2>&1; then
  # CircleCI may load the checkout key into the job's SSH agent instead, which ssh uses.
  case "${{CIRCLE_REPOSITORY_URL:-}}" in
    git@*|ssh://*)
      echo "WARNING: \$CHECKOUT_KEY isn't set and the SSH agent holds no key, so an SSH checkout of $CIRCLE_REPOSITORY_URL may fail: check the project has a checkout key (Project Settings, SSH Keys), or add one with add_ssh_keys" >&2
      ;;
  esac
fi"#,
        keys.join("\n")
    )
}

/// Each line of `setup`, checked by every path that runs it: the hosts' keys, the checkout key
/// written for the owner alone, and batch mode, in that order.
#[cfg(test)]
pub(crate) fn assert_prepared(script: &str) {
    for host in ["github.com", "bitbucket.org", "gitlab.com"] {
        for kind in ["ssh-ed25519", "ecdsa-sha2-nistp256", "ssh-rsa"] {
            assert!(
                script.contains(&format!("{host} {kind} AAAA")),
                "{host} {kind}: {script}"
            );
        }
    }
    let hosts = script.find("' >> ~/.ssh/known_hosts").expect("known_hosts");
    let batch = (script.find(r#"CIGEN_SSH="ssh -o BatchMode=yes -o StrictHostKeyChecking=yes""#))
        .expect("batch mode and strict host key checking");
    let key = (script.find(r#"(umask 077; printf '%s\n' "$CHECKOUT_KEY" > "$cigen_key")"#))
        .expect("the checkout key");
    let only = (script.find(r#"CIGEN_SSH="$CIGEN_SSH -i '$cigen_key' -o IdentitiesOnly=yes""#))
        .expect("only the checkout key");
    assert!(hosts < batch && batch < key && key < only, "{script}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setup_writes_keys_and_batch_mode() {
        let script = setup();
        assert_prepared(&script);
        assert!(!script.contains("keyscan"), "{script}");
        assert!(!script.contains("exit"), "{script}");
        assert!(script.contains("git@*|ssh://*)"), "{script}");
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
