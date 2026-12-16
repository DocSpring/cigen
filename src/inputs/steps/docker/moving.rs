//! Commands that move images between the engine and a registry, and start nothing (#806):
//! `pull`, `push`, `tag` and `manifest inspect`, with `image pull|push|tag`. An image reference
//! there names no file and no script, so the strict reader accepts one cigen can't see. The walk
//! then holds a pull or tag by such a reference as a hidden input of anything later in the job
//! that may run an image (`docker::runs`).

/// What a moving command does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::inputs) enum Moving {
    Pull,
    Push,
    Tag,
    Inspect,
}

/// Options of the moving commands that take no value, from `docker pull|push|manifest inspect
/// --help`, podman-pull(1) and nerdctl's command reference.
const FLAGS: &[&str] = &[
    "-a",
    "--all-tags",
    "--all-platforms",
    "--disable-content-trust",
    "-q",
    "--quiet",
    "--insecure",
    "-v",
    "--verbose",
];

/// Options of the moving commands that take the next word as their value.
const VALUES: &[&str] = &["--platform"];

/// What `program` (`docker`, `podman` or `nerdctl`) does with `args`, the words after it, and
/// the indexes in `args` of its image references, when it's a moving command whose every option
/// cigen knows and whose references stand where the command reads them. `None` for anything else.
pub(in crate::inputs) fn moving(program: &str, args: &[&str]) -> Option<(Moving, Vec<usize>)> {
    if !super::globals::is_tool(program) {
        return None;
    }
    let rest = super::globals::after_globals(program, args).ok()?;
    let at = args.len() - rest.len();
    let (what, skip, count) = match rest {
        ["pull", ..] => (Moving::Pull, 1, 1..=1),
        ["image", "pull", ..] => (Moving::Pull, 2, 1..=1),
        ["push", ..] => (Moving::Push, 1, 1..=1),
        ["image", "push", ..] => (Moving::Push, 2, 1..=1),
        ["tag", ..] => (Moving::Tag, 1, 2..=2),
        ["image", "tag", ..] => (Moving::Tag, 2, 2..=2),
        // `manifest inspect [list] image`.
        ["manifest", "inspect", ..] => (Moving::Inspect, 2, 1..=2),
        _ => return None,
    };
    let mut positions = Vec::new();
    let mut index = at + skip;
    while let Some(arg) = args.get(index) {
        if *arg == "--" {
            positions.extend(index + 1..args.len());
            break;
        }
        if arg.starts_with('-') {
            let joined = (arg.split_once('=')).is_some_and(|(name, _)| VALUES.contains(&name));
            if VALUES.contains(arg) {
                index += 1;
            } else if !FLAGS.contains(arg) && !joined {
                return None;
            }
        } else {
            positions.push(index);
        }
        index += 1;
    }
    count
        .contains(&positions.len())
        .then_some((what, positions))
}

/// Whether `args[at]`, among the words after `program`, is the value of a build's `--build-arg`
/// (`--build-arg NAME=value`, or the whole `--build-arg=NAME=value`).
pub(in crate::inputs) fn build_arg_at(program: &str, args: &[&str], at: usize) -> bool {
    if !super::globals::is_tool(program) {
        return false;
    }
    let Ok(rest) = super::globals::after_globals(program, args) else {
        return false;
    };
    let building = matches!(
        rest,
        ["build", ..] | ["buildx" | "image" | "builder", "build", ..]
    );
    let value = (at > 0 && args[at - 1] == "--build-arg")
        || args
            .get(at)
            .is_some_and(|arg| arg.starts_with("--build-arg="));
    building && value
}

/// The moving command in `words`, wherever `docker`, `podman` or `nerdctl` stands in it (after
/// `sudo`, `env` and the like), with its image references as written.
pub(super) fn moving_in(words: &[&str]) -> Option<(Moving, Vec<String>)> {
    words.iter().enumerate().find_map(|(index, word)| {
        let program = word.rsplit('/').next().unwrap_or(word);
        let args = &words[index + 1..];
        let (what, positions) = moving(program, args)?;
        Some((
            what,
            positions.iter().map(|at| args[*at].to_string()).collect(),
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::{Moving, moving};

    #[test]
    fn each_moving_commands_references_are_found() {
        type Case<'a> = (&'a str, &'a [&'a str], Option<(Moving, Vec<usize>)>);
        let cases: &[Case] = &[
            ("docker", &["pull", "ci:1"], Some((Moving::Pull, vec![1]))),
            (
                "docker",
                &["image", "pull", "-q", "ci:1"],
                Some((Moving::Pull, vec![3])),
            ),
            (
                "podman",
                &["pull", "--platform", "linux/amd64", "ci:1"],
                Some((Moving::Pull, vec![3])),
            ),
            (
                "docker",
                &["pull", "--platform=linux/arm64", "ci:1"],
                Some((Moving::Pull, vec![2])),
            ),
            (
                "docker",
                &["--context", "ci", "tag", "a", "b"],
                Some((Moving::Tag, vec![3, 4])),
            ),
            ("nerdctl", &["push", "b"], Some((Moving::Push, vec![1]))),
            (
                "docker",
                &["manifest", "inspect", "--verbose", "ci:1"],
                Some((Moving::Inspect, vec![3])),
            ),
            // An option cigen doesn't know may take a value it would read as a reference.
            ("docker", &["pull", "--creds", "u:p", "ci:1"], None),
            ("docker", &["--weird", "pull", "ci:1"], None),
            // Too many or too few references: something else stands among them.
            ("docker", &["pull", "a", "b"], None),
            ("docker", &["tag", "a"], None),
            ("docker", &["run", "ci:1"], None),
            ("make", &["pull", "ci:1"], None),
        ];
        for (program, args, expected) in cases {
            assert_eq!(&moving(program, args), expected, "{program} {args:?}");
        }
    }
}
