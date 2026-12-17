//! Finding Docker builds in a script's shell words (`shell_tokens`): the program, its global
//! options, the build subcommand, and the build's options, its one context and its `-f` file.

use crate::inputs::paths::SEPARATORS;

/// One Docker build a script runs.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::inputs::steps) enum Build {
    /// A build of `context` (`-` for standard input) with the Dockerfile `file`, both as
    /// written; with no `file`, the context's own `Dockerfile`.
    Context {
        context: String,
        file: Option<String>,
        /// The names it tags the image with (`-t`, `--tag`), as written.
        tags: Vec<String>,
        /// Its `--build-arg`s, which the Dockerfile's `FROM` can read.
        build_args: super::dockerfile::BuildArgs,
        /// The command itself makes it a BuildKit build: `docker buildx build`, or
        /// `DOCKER_BUILDKIT=1` written before `docker build` (`builder.rs`).
        buildkit: bool,
    },
    /// A build cigen can't read, and why.
    Unreadable(String),
}

/// A build's options that take no value. Every other option takes the next word, unless it's
/// written `--name=value`.
const BUILD_FLAGS: &[&str] = &[
    "--load",
    "--push",
    "--pull",
    "--no-cache",
    "-q",
    "--quiet",
    "--rm",
    "--force-rm",
    "--squash",
    "--compress",
    "--disable-content-trust",
    "--check",
    "-D",
    "--debug",
];

/// Words that mean a build where a global option cigen doesn't know stands before them.
const BUILD_WORDS: &[&str] = &["build", "buildx", "bake"];

/// The Docker builds in `tokens`, in order.
pub(in crate::inputs::steps) fn builds(tokens: &[String]) -> Vec<Build> {
    tokens
        .split(|token| SEPARATORS.contains(&token.as_str()))
        .filter_map(|command| build_in(&without_redirections(command)))
        .collect()
}

/// A command's words without its redirections (`> log`, `2>&1`, `<<EOF`), which aren't
/// arguments.
pub(super) fn without_redirections(command: &[String]) -> Vec<&str> {
    let mut words = Vec::new();
    let mut skip_next = false;
    for word in command {
        if std::mem::take(&mut skip_next) {
            continue;
        }
        let operator = word.trim_start_matches(|c: char| c.is_ascii_digit());
        if operator.starts_with(['<', '>']) || operator.starts_with("&>") {
            // An operator alone takes the next word as its file.
            skip_next = operator.trim_end_matches(['<', '>', '&', '|']).is_empty();
            continue;
        }
        words.push(word.as_str());
    }
    words
}

/// The build a command runs, wherever `docker`, `podman` or `nerdctl` stands in it (after `sudo`, `env`,
/// `timeout 9` and the like).
pub(super) fn build_in(words: &[&str]) -> Option<Build> {
    for (index, word) in words.iter().enumerate() {
        let program = word.rsplit('/').next().unwrap_or(word);
        let args = &words[index + 1..];
        let mut found = match program {
            "docker" | "podman" | "nerdctl" => subcommand(program, args),
            _ => None,
        };
        // `DOCKER_BUILDKIT=1 docker build` (or after `env`): BuildKit for this command.
        let assigned = (words[..index].iter())
            .filter_map(|word| word.strip_prefix("DOCKER_BUILDKIT="))
            .next_back()
            .is_some_and(super::builder::is_on);
        if let Some(Build::Context { buildkit, .. }) = &mut found
            && program == "docker"
            && assigned
        {
            *buildkit = true;
        }
        if found.is_some() {
            return found;
        }
    }
    None
}

/// After the program: its global options, then the subcommand.
fn subcommand(program: &str, args: &[&str]) -> Option<Build> {
    let rest = match super::globals::after_globals(program, args) {
        Ok(rest) => rest,
        Err(why) => {
            return args
                .iter()
                .any(|word| BUILD_WORDS.contains(word))
                .then(|| Build::Unreadable(format!("{why}, which may be a Docker build")));
        }
    };
    match rest {
        ["build", tail @ ..] | ["image" | "builder", "build", tail @ ..] => {
            Some(build(program, tail))
        }
        ["buildx", tail @ ..] => buildx(program, tail),
        ["bake", ..] => Some(bake(program)),
        _ => None,
    }
}

/// After `buildx`: its own `--builder`, then `build` (or `b`) or `bake`.
fn buildx(program: &str, args: &[&str]) -> Option<Build> {
    let mut index = 0;
    loop {
        match args.get(index) {
            Some(&"--builder") => index += 2,
            Some(arg) if arg.starts_with("--builder=") || ["-D", "--debug"].contains(arg) => {
                index += 1
            }
            _ => break,
        }
    }
    match args.get(index..).unwrap_or_default() {
        // Docker's `buildx` is BuildKit; `podman buildx` is an alias of `podman build`.
        ["build" | "b", tail @ ..] => Some(match build(program, tail) {
            Build::Context {
                context,
                file,
                tags,
                build_args,
                ..
            } => Build::Context {
                context,
                file,
                tags,
                build_args,
                buildkit: program == "docker",
            },
            unreadable => unreadable,
        }),
        ["bake", ..] => Some(bake(program)),
        _ => None,
    }
}

fn bake(program: &str) -> Build {
    Build::Unreadable(format!(
        "`{program} buildx bake`, whose build contexts are in files cigen doesn't read"
    ))
}

/// A build's options and its one context.
fn build(program: &str, args: &[&str]) -> Build {
    let mut file = None;
    let mut tags = Vec::new();
    let mut build_args = super::dockerfile::BuildArgs::default();
    let mut positional = Vec::new();
    let mut options = true;
    let mut index = 0;
    while let Some(arg) = args.get(index).copied() {
        index += 1;
        if !options || !arg.starts_with('-') || arg == "-" {
            positional.push(arg);
            continue;
        }
        if arg == "--" {
            options = false;
        } else if arg == "--build-context" {
            let Some(value) = args.get(index) else {
                return Build::Unreadable(format!("`{program} build {arg}` with no context"));
            };
            build_args.add_context(value);
            index += 1;
        } else if let Some(value) = arg.strip_prefix("--build-context=") {
            build_args.add_context(value);
        } else if arg == "-f" || arg == "--file" {
            let Some(value) = args.get(index) else {
                return Build::Unreadable(format!("`{program} build {arg}` with no Dockerfile"));
            };
            file = Some(value.to_string());
            index += 1;
        } else if arg == "--build-arg" {
            if let Some(value) = args.get(index) {
                build_args.add_arg(value);
            }
            index += 1;
        } else if let Some(value) = arg.strip_prefix("--build-arg=") {
            build_args.add_arg(value);
        } else if arg == "-t" || arg == "--tag" {
            tags.extend(args.get(index).map(|tag| tag.to_string()));
            index += 1;
        } else if let Some(value) = arg.strip_prefix("--tag=") {
            tags.push(value.to_string());
        } else if let Some(value) = arg
            .strip_prefix("-t")
            .filter(|value| !value.is_empty() && !arg.starts_with("--"))
        {
            tags.push(value.strip_prefix('=').unwrap_or(value).to_string());
        } else if let Some(value) = arg.strip_prefix("--file=") {
            file = Some(value.to_string());
        } else if let Some(value) = arg.strip_prefix("-f").filter(|_| !arg.starts_with("--")) {
            file = Some(value.strip_prefix('=').unwrap_or(value).to_string());
        } else if (arg.starts_with("--") && arg.contains('=')) || BUILD_FLAGS.contains(&arg) {
        } else if arg.starts_with("--") || arg.chars().count() == 2 {
            index += 1;
        } else {
            return Build::Unreadable(format!(
                "`{arg}`, short options together in `{program} build`, which cigen doesn't read"
            ));
        }
    }
    match positional.as_slice() {
        [context] => Build::Context {
            context: context.to_string(),
            file,
            tags,
            build_args,
            buildkit: false,
        },
        _ => Build::Unreadable(format!(
            "`{program} build` with {} words where one build context belongs",
            positional.len()
        )),
    }
}
