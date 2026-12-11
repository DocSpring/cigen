//! Whether a `git` command prints what the commit being tested holds (#635's sixth and seventh
//! reviews). Only `HEAD` or `@` (with `:path` or `^{…}`, never `~N` or `^N`), a literal SHA, or
//! the index (`:path`) are that commit; every other revision (`HEAD~1`, `main`, `fork/main`, a
//! tag, `ORIG_HEAD`) may hold anything, and so may a ref sweep (`--all`) or a server.

/// Subcommands that read a server, or refs other than the commit being tested (every branch,
/// tag, note or stash, and what a fetch left), whatever their words.
const ELSEWHERE: &[&str] = &[
    "fetch",
    "pull",
    "clone",
    "ls-remote",
    "submodule",
    "lfs",
    "remote",
    "push",
    "request-pull",
    "for-each-ref",
    "show-ref",
    "branch",
    "tag",
    "reflog",
    "stash",
    "notes",
    "name-rev",
    "worktree",
    "bundle",
];

/// Options that read every ref of a kind, or a server (`git archive --remote=`).
const SWEEPS: &[&str] = &[
    "--all",
    "--branches",
    "--remotes",
    "--tags",
    "--glob",
    "--exclude",
    "--remote",
    "--reflog",
    "--walk-reflogs",
    "--alternate-refs",
    "--bisect",
    "-g",
];

/// Options whose value is the next word, not a revision (`git log -n 5`, `--format x`).
const VALUES: &[&str] = &[
    "-n",
    "--max-count",
    "--skip",
    "-L",
    "-S",
    "-G",
    "--author",
    "--committer",
    "--grep",
    "--format",
    "--pretty",
    "--since",
    "--until",
    "--after",
    "--before",
    "--prefix",
    "--output",
    "-o",
    "--date",
    "-e",
    "--depth",
    "--path-format",
];

/// Subcommands whose words before `--` are files, never revisions: they read the work tree or
/// the index, which hold the commit being tested and what the job wrote.
const PATHS_ONLY: &[&str] = &[
    "status",
    "ls-files",
    "add",
    "rm",
    "mv",
    "check-ignore",
    "check-attr",
    "config",
    "var",
    "hash-object",
    "version",
    "help",
    "init",
    "clean",
    "apply",
    "am",
];

/// Whether `git` with `words` (its subcommand first) may print what the commit being tested
/// doesn't hold.
pub(super) fn reads_elsewhere(words: &[&str]) -> bool {
    let Some((subcommand, rest)) = words.split_first() else {
        return false;
    };
    if ELSEWHERE.contains(subcommand) {
        return true;
    }
    let paths_only = PATHS_ONLY.contains(subcommand);
    let mut rest = rest.iter();
    while let Some(word) = rest.next() {
        let word = word.trim_matches(['"', '\'']);
        if word == "--" {
            return false;
        }
        if word.starts_with('-') {
            let option = word.split_once('=').map_or(word, |(option, _)| option);
            if SWEEPS.contains(&option) {
                return true;
            }
            if VALUES.contains(&word) {
                rest.next();
            }
            continue;
        }
        if !paths_only && !tested_commit(word) {
            return true;
        }
    }
    false
}

/// Whether the revision word `word` (or a `rev:path` or a `a..b` range) names only the commit
/// being tested or the index.
fn tested_commit(word: &str) -> bool {
    let revision = word.split_once(':').map_or(word, |(revision, _)| revision);
    if revision.is_empty() {
        // `:path`, the index.
        return true;
    }
    let ends: Vec<&str> = if revision.contains("..") {
        revision
            .split("..")
            .map(|end| end.trim_start_matches('.'))
            .collect()
    } else {
        vec![revision]
    };
    ends.iter().all(|end| {
        let end = end.strip_suffix("^{}").unwrap_or(end);
        let end = (end.find("^{").map_or(end, |at| &end[..at])).trim_start_matches('^');
        end.is_empty()
            || end == "HEAD"
            || end == "@"
            || ((7..=40).contains(&end.len()) && end.chars().all(|c| c.is_ascii_hexdigit()))
    })
}
