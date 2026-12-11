//! The options `docker`, `podman` and `nerdctl` take before their subcommand (`docker --context
//! ci cp …`, `nerdctl --namespace k8s.io run …`), from each tool's own reference: `docker
//! --help`, podman(1) and nerdctl's command reference. An option cigen doesn't know may take a
//! value it would read as the subcommand, so it's reported, and a reader that finds a command it
//! reads among the words after it makes the job always run.

/// Each tool's options before the subcommand that take no value.
fn flags(program: &str) -> &'static [&'static str] {
    match program {
        "docker" => &["-D", "--debug", "--tls", "--tlsverify"],
        "podman" => &["-r", "--remote", "--syslog", "--transient-store"],
        "nerdctl" => &[
            "--debug",
            "--debug-full",
            "--insecure-registry",
            "--selinux-enabled",
        ],
        _ => &[],
    }
}

/// Each tool's options before the subcommand that take the next word as their value.
fn values(program: &str) -> &'static [&'static str] {
    match program {
        "docker" => &[
            "--config",
            "-c",
            "--context",
            "-H",
            "--host",
            "-l",
            "--log-level",
            "--tlscacert",
            "--tlscert",
            "--tlskey",
        ],
        "podman" => &[
            "-c",
            "--connection",
            "--config",
            "--conmon",
            "--cdi-spec-dir",
            "--cgroup-manager",
            "--events-backend",
            "--hooks-dir",
            "--identity",
            "--imagestore",
            "--log-level",
            "--module",
            "--network-config-dir",
            "--out",
            "--root",
            "--runroot",
            "--runtime",
            "--runtime-flag",
            "--ssh",
            "--storage-driver",
            "--storage-opt",
            "--tls-ca",
            "--tls-cert",
            "--tls-details",
            "--tls-key",
            "--tmpdir",
            "--url",
            "--volumepath",
        ],
        "nerdctl" => &[
            "-a",
            "--address",
            "-H",
            "--host",
            "-n",
            "--namespace",
            "--snapshotter",
            "--storage-driver",
            "--cni-path",
            "--cni-netconfpath",
            "--data-root",
            "--cgroup-manager",
            "--host-gateway-ip",
            "--userns-remap",
            "--log-file",
        ],
        _ => &[],
    }
}

/// The words from `program`'s subcommand on, past its global options, or why cigen can't tell
/// where the subcommand is (an option it doesn't know, or one with no value).
pub(super) fn after_globals<'a>(
    program: &str,
    args: &'a [&'a str],
) -> Result<&'a [&'a str], String> {
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        if !arg.starts_with('-') {
            break;
        }
        // `--name=value`, and `-H=value`: Docker takes a short option's value after `=` too.
        let joined = (arg.split_once('='))
            .is_some_and(|(name, _)| name.starts_with("--") || values(program).contains(&name));
        if flags(program).contains(arg) || joined {
            index += 1;
        } else if values(program).contains(arg) {
            index += 2;
        } else {
            return Err(format!(
                "`{program} {arg}`, an option cigen doesn't know before the command it runs"
            ));
        }
    }
    Ok(args.get(index..).unwrap_or_default())
}

/// Whether `word` names a Docker-like tool whose options [`after_globals`] knows.
pub(super) fn is_tool(word: &str) -> bool {
    matches!(word, "docker" | "podman" | "nerdctl")
}

#[cfg(test)]
mod tests {
    use super::after_globals;

    #[test]
    fn each_tools_global_options_are_passed() {
        assert_eq!(
            after_globals("docker", &["--context", "default", "cp", "a", "b:/c"]),
            Ok(&["cp", "a", "b:/c"][..])
        );
        assert_eq!(
            after_globals("nerdctl", &["--namespace", "k8s.io", "run", "x"]),
            Ok(&["run", "x"][..])
        );
        for joined in ["-H=unix:///d.sock", "--host=unix:///d.sock", "-c=ci"] {
            assert_eq!(
                after_globals("docker", &[joined, "cp", "a", "b:/c"]),
                Ok(&["cp", "a", "b:/c"][..]),
                "{joined}"
            );
        }
        // A flag takes no value, so `-D=x` is nothing Docker reads.
        assert!(after_globals("docker", &["-D=x", "cp"]).is_err());
        assert_eq!(
            after_globals("podman", &["--remote", "--url=ssh://h", "run"]),
            Ok(&["run"][..])
        );
        assert_eq!(
            after_globals("docker", &["-D", "-l", "info", "ps"]),
            Ok(&["ps"][..])
        );
    }

    #[test]
    fn an_unknown_option_is_reported() {
        assert!(after_globals("docker", &["--namespace", "x", "run"]).is_err());
        assert!(after_globals("nerdctl", &["--weird", "run"]).is_err());
    }
}
