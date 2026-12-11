//! Whether a write into the project holds content cigen can't see (#635's fourth and fifth
//! reviews): then the root and every parent of the folder it fills count as written, since a
//! tool given `.` may read what it left. Content cigen sees (a copy of a project file, the output
//! of a command with literal words: `cargo test > test.log`, `echo ok > out.txt`) counts only for
//! the folders that hold it.

/// Programs whose output comes from the network, another machine or a container: whatever their
/// words, what they print or write can differ between runs with the same hash. `git` is in
/// [`GIT_NETWORK`], by subcommand, or by a word naming another ref; `docker` and `podman` in [`CONTAINERS`].
const NETWORK: &[&str] = &[
    "curl", "wget", "gh", "aws", "gcloud", "gsutil", "az", "azcopy", "rclone", "kubectl", "helm",
    "ssh", "scp", "sftp", "nc", "ncat", "netcat", "socat", "telnet", "http", "https", "xh", "xhs",
    "httpie", "aria2c", "axel", "oras", "crane", "skopeo", "dig", "nslookup", "openssl",
];

/// `git` subcommands that read a server, whatever their words. Any other reads the checkout
/// being tested (`git rev-parse HEAD`, `git show HEAD:x`), unless a word names another ref
/// ([`OTHER_REFS`]; #635's sixth review).
const GIT_NETWORK: &[&str] = &["fetch", "pull", "clone", "ls-remote", "submodule"];

/// Parts of a word that name a ref other than the commit being tested: a remote's branch, what
/// a fetch left, or an upstream, alone or in a range (`origin/main..HEAD`).
const OTHER_REFS: &[&str] = &[
    "origin/",
    "upstream",
    "FETCH_HEAD",
    "refs/remotes/",
    "@{u}",
    "@{upstream}",
    "@{push}",
];

/// `docker` and `podman` subcommands that run a container, whose output is the image's.
const CONTAINERS: &[&str] = &["run", "exec", "compose", "cp", "logs", "pull"];

/// Variables whose value cigen places as the workspace: a path under them is in the project.
const WORKSPACE_VARIABLES: &[&str] = &["GITHUB_WORKSPACE", "PWD"];

/// Whether the command `name` with the words `texts` writes content cigen can't see: a program
/// that reads the network, another machine, a container or another git ref ([`NETWORK`]), a
/// `tee`'s input, any word given a URL, scp's or rsync's `host:path`, a path outside the project
/// (`cat /tmp/x.sh`, `dd if=/tmp/x.sh`, `cp ~/x .`), or a word holding a value cigen doesn't see
/// (`printf "%s" "$SCRIPT"`, `${{ … }}`, `$(…)`), other than `$GITHUB_WORKSPACE` or `$PWD`.
pub(in crate::inputs) fn unseen_source(name: &str, texts: &[&str]) -> bool {
    if name == "tee" || reads_elsewhere(name, texts) {
        return true;
    }
    texts.iter().any(|text| {
        let bare = text.trim_matches(['"', '\'']);
        let value = bare.split_once('=').map_or(bare, |(_, value)| value);
        let value = value.trim_matches(['"', '\'']);
        let host = matches!(name, "scp" | "rsync")
            && value.split_once(':').is_some_and(|(host, _)| {
                !host.is_empty() && !host.contains('/') && !host.starts_with('-')
            });
        value.contains("://")
            || host
            || (value.starts_with(['/', '~']) && !value.starts_with("/dev/"))
            || holds_unseen_value(text)
    })
}

/// Whether `name` with `texts` reads the network, another machine, a container or another git
/// ref ([`NETWORK`], [`GIT_ELSEWHERE`], [`CONTAINERS`]).
fn reads_elsewhere(name: &str, texts: &[&str]) -> bool {
    let subcommand = subcommand(texts);
    let under = |list: &[&str]| subcommand.is_some_and(|sub| list.contains(&sub));
    NETWORK.contains(&name)
        || (name == "git" && (under(GIT_NETWORK) || names_another_ref(texts)))
        || (matches!(name, "docker" | "podman") && under(CONTAINERS))
}

/// Whether a word of `texts` names a ref other than the commit being tested ([`OTHER_REFS`]).
fn names_another_ref(texts: &[&str]) -> bool {
    (texts.iter()).any(|text| OTHER_REFS.iter().any(|other| text.contains(other)))
}

/// Global options of `git`, `docker` and `podman` whose value is the next word (`git -C sub`).
const GLOBAL_VALUES: &[&str] = &[
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "-H",
    "--host",
    "--context",
    "--config",
    "--log-level",
    "--url",
    "--connection",
];

/// The first word of `texts` that isn't a global option or its value.
fn subcommand<'a>(texts: &[&'a str]) -> Option<&'a str> {
    let mut words = texts.iter();
    while let Some(word) = words.next() {
        if GLOBAL_VALUES.contains(word) {
            words.next();
        } else if !word.starts_with('-') {
            return Some(word);
        }
    }
    None
}

/// Whether `text` holds a value cigen doesn't see: a variable other than [`WORKSPACE_VARIABLES`],
/// an expression (`${{ … }}`), a command's output (`$(…)`, a backquote) or an arithmetic one.
fn holds_unseen_value(text: &str) -> bool {
    if text.contains('`') {
        return true;
    }
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        let after = &rest[at + 1..];
        let name = after.strip_prefix('{').unwrap_or(after);
        if after.starts_with('(') || name.starts_with('{') {
            return true;
        }
        let end = name
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(name.len());
        // A `$` before nothing a shell expands (`$`, `$/`) is a literal dollar.
        let expands = end > 0 || name.starts_with(['@', '*', '#', '?', '!', '-', '$']);
        if expands && !WORKSPACE_VARIABLES.contains(&&name[..end]) {
            return true;
        }
        rest = after;
    }
    false
}
