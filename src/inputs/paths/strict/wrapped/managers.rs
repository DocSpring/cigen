//! Package managers, version managers and build tools, read positively. Their words are
//! subcommands, packages and targets, but a subcommand may run a program named after it
//! (`npm exec`, `bundle exec` and its abbreviations `e`, `ex` and `exe`, `pnpm dlx`), and some
//! run an unknown word as a program (`pnpm cp …`, `yarn cp …`, `gh <extension>`). So a manager
//! is trusted only when its first word that isn't an option is a subcommand on its own table,
//! matched exactly, and no word is `exec`, `run`, `x` or `dlx`; otherwise it counts as a wrapper
//! and each program named after it is read. A build tool's words are targets, read from files
//! the job declares: it is trusted unless a word runs a program.
//!
//! Options that run a program are refused whatever the subcommand: `cmake -E` with a command
//! not on [`CMAKE_E`], go's `-exec`, `-toolexec` and `-vettool`, cargo's `--config`, a shell
//! alias for gh (`--shell`, an expansion starting `!`, `gh alias import`), maven's `exec:` goals,
//! apt's `-o` and `-c` in any case (`APT::Update::Post-Invoke`, `DPkg::Pre-Invoke`), npm's
//! `--script-shell`, `--node-options`, `--userconfig` and `--globalconfig`, abbreviated too, and
//! `npm config set`, helm's `--post-renderer` and pacman's `--hookdir` and `--config`.

mod languages;
mod systems;

use super::super::Refusal;
use super::super::lex::Word;

/// What a manager with its arguments does.
pub(super) enum Read<'a> {
    /// Not a manager or build tool.
    Other,
    /// It runs no program named among its arguments.
    Trusted,
    /// It may run each program named after it.
    Wraps,
    /// It runs this text as a shell's (`bun exec '…'`).
    Text(&'a str),
}

/// A manager's names, its subcommands that run no program named after them, and its options
/// before the subcommand that take the next word as their value: each a list split on spaces.
struct Manager {
    names: &'static str,
    subcommands: &'static str,
    valued: &'static str,
}

/// Every manager, each family in its own module.
const MANAGERS: &[&[Manager]] = &[languages::MANAGERS, systems::MANAGERS];

/// Build tools, whose words are targets in files the job declares, and pacman, whose are packages.
const TARGETS: &str = "make gmake cmake ninja just task rake gradle gradlew mvn mvnw bazel \
    bazelisk mix rebar3 pacman";

/// Subcommands that run a program named after them.
const RUNNING: &[&str] = &["exec", "run", "x", "dlx"];

/// `cmake -E`'s commands that run nothing and write nothing outside their arguments' own paths.
const CMAKE_E: &str = "echo echo_append make_directory remove remove_directory rm true false \
    sleep capabilities md5sum sha1sum sha256sum sha512sum compare_files environment cat";

/// apt's `-o` settings that run nothing: retries, timeouts, assumed answers, and dpkg's `--force-`
/// options. Not all of `Acquire::`: its `http::Proxy-Auto-Detect` names a program.
const APT_SETTINGS: &[&str] = &[
    "Acquire::Retries",
    "Acquire::ForceIPv4",
    "Acquire::ForceIPv6",
    "Acquire::Languages",
    "Acquire::Queue-Mode",
    "Acquire::CompressionTypes::",
    "Acquire::http::Timeout",
    "Acquire::https::Timeout",
    "Acquire::http::Pipeline-Depth",
    "Acquire::Check-Valid-Until",
    "APT::Get::",
    "APT::Install-Recommends",
    "APT::Install-Suggests",
    "Dpkg::Use-Pty",
    "Dpkg::Options::=--force-",
    "Dpkg::Options::=\"--force-",
];

/// npm's options that run a program or name a file of settings that may (`--node-opt` is
/// `--node-options`: npm takes a long option abbreviated).
const NPM_OPTIONS: &[&str] = &[
    "--node-options",
    "--script-shell",
    "--shell-emulator",
    "--userconfig",
    "--globalconfig",
];

/// Settings `npm config set` (and pnpm's and yarn's) may write: none runs a program.
const NPM_KEYS: &str = "registry store-dir cache loglevel audit fund progress update-notifier \
    strict-ssl fetch-retries fetch-retry-mintimeout fetch-retry-maxtimeout fetch-timeout \
    legacy-peer-deps engine-strict save-exact save-prefix package-lock auto-install-peers \
    provenance access always-auth email init-author-name init-author-email \
    enableTelemetry npmRegistryServer nodeLinker enableGlobalCache";

/// Why an option that runs a program is refused.
const RUNS: &str = "a package manager's or build tool's option that runs a program";

fn listed(list: &str, name: &str) -> bool {
    list.split_whitespace().any(|item| item == name)
}

/// An option, a toolchain (`cargo +nightly`) or a version (`bundle _2.5.0_`).
fn is_option(text: &str) -> bool {
    text.starts_with(['-', '+']) || (text.len() > 2 && text.starts_with('_') && text.ends_with('_'))
}

/// Whether the long option `text` (`--name` or `--name=value`) is `option`, or a prefix of it.
fn names(text: &str, option: &str) -> bool {
    let name = text.split_once('=').map_or(text, |(name, _)| name);
    name.len() > 2 && name.starts_with("--") && option.starts_with(name)
}

/// What `program` with `args` does, or a refusal when an option runs a program.
pub(super) fn read<'a>(program: &str, args: &'a [Word], at: usize) -> Result<Read<'a>, Refusal> {
    refuse(program, args, at)?;
    let runs = args
        .iter()
        .any(|word| RUNNING.contains(&word.text.as_str()));
    if listed(TARGETS, program) {
        return Ok(if runs { Read::Wraps } else { Read::Trusted });
    }
    let Some(manager) = MANAGERS
        .iter()
        .copied()
        .flatten()
        .find(|manager| listed(manager.names, program))
    else {
        return Ok(Read::Other);
    };
    let Some(index) = subcommand(args, manager.valued) else {
        return Ok(Read::Wraps);
    };
    let word = args[index].text.as_str();
    if program == "corepack" && matches!(word, "npm" | "pnpm" | "yarn") {
        return read(word, &args[index + 1..], at);
    }
    if program == "bun" && word == "exec" {
        return Ok(args
            .get(index + 1)
            .map_or(Read::Wraps, |script| Read::Text(&script.text)));
    }
    Ok(if !runs && listed(manager.subcommands, word) {
        Read::Trusted
    } else {
        Read::Wraps
    })
}

/// The index of the first word of `args` that isn't an option or the value of one on `valued`.
fn subcommand(args: &[Word], valued: &str) -> Option<usize> {
    let mut index = 0;
    while let Some(text) = args.get(index).map(|word| word.text.as_str()) {
        if text == "--" {
            return None;
        }
        if !is_option(text) {
            return Some(index);
        }
        index += if listed(valued, text) { 2 } else { 1 };
    }
    None
}

/// Refuses an option of `program` that runs a program.
fn refuse(program: &str, args: &[Word], at: usize) -> Result<(), Refusal> {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    let any = |test: &dyn Fn(&str) -> bool| texts.iter().any(|text| test(text));
    let refused = match program {
        "cmake" => {
            let commands = texts.windows(2).filter(|pair| pair[0] == "-E");
            let mut commands = commands.map(|pair| pair[1]);
            if commands.any(|command| !listed(CMAKE_E, command)) || texts.last() == Some(&"-E") {
                return Err(("a `cmake -E` command cigen doesn't read", at));
            }
            false
        }
        "go" => any(&|text| {
            let name = text.trim_start_matches('-');
            let name = name.split_once('=').map_or(name, |(name, _)| name);
            text.starts_with('-') && matches!(name, "exec" | "toolexec" | "vettool")
        }),
        "cargo" => any(&|text| names(text, "--config")),
        "gh" => {
            let mut words = texts.iter().filter(|text| !is_option(text));
            words.next() == Some(&"alias")
                && match words.next() {
                    Some(&"import") => true,
                    Some(&"set") => {
                        words.any(|word| word.starts_with('!'))
                            || any(&|text| text == "-s" || names(text, "--shell"))
                    }
                    _ => false,
                }
        }
        "mvn" | "mvnw" => {
            any(&|text| text.starts_with("exec:") || text.contains("exec-maven-plugin"))
        }
        "apt-get" | "apt" | "aptitude" => apt(&texts),
        "npm" | "pnpm" | "yarn" | "bun" => node_manager(program, &texts),
        "helm" => any(&|text| names(text, "--post-renderer")),
        "pacman" => any(&|text| names(text, "--hookdir") || names(text, "--config")),
        _ => false,
    };
    if refused {
        return Err((RUNS, at));
    }
    Ok(())
}

/// Whether a node package manager's options run a program, or `config set` writes a setting
/// every later command reads (`npm config set node-options=…`). Any word may be the command, not
/// only the first: an option's value can stand before it (`npm --loglevel warn config set`).
fn node_manager(program: &str, texts: &[&str]) -> bool {
    let options = texts.iter().any(|text| {
        NPM_OPTIONS.iter().any(|option| names(text, option))
            || (text.starts_with('-') && (text.contains("shell") || text.contains("node-options")))
    });
    let words: Vec<&str> = texts
        .iter()
        .copied()
        .filter(|text| !is_option(text))
        .collect();
    let config = (0..words.len()).any(|at| {
        let mut rest = words[at + 1..].iter().copied();
        match settings_command(program, words[at]) {
            Some("set") => rest.next().is_none_or(|key| !npm_key(key)),
            Some(_) => match rest.next() {
                Some("set") => rest.next().is_none_or(|key| !npm_key(key)),
                next => matches!(next, Some("edit" | "delete" | "rm" | "del" | "fix")),
            },
            None => false,
        }
    });
    options || config
}

/// The settings command a node manager reads `word` as: `config` (its alias `c`) or `set`.
/// npm, unlike pnpm, yarn and bun, also takes a unique prefix of a command name (`deref` in its
/// `lib/utils/cmd-list.js`): `co` to `confi` are prefixes of `config` alone or of `config` and
/// `completion` (an error), so each counts as `config`; `s` and `se` are aliases of `search`.
/// Its camelCase spellings gain a `-`, so they're never these. `config`'s own subcommands are
/// matched exactly.
fn settings_command(program: &str, word: &str) -> Option<&'static str> {
    match word {
        "config" | "c" => Some("config"),
        // yarn's `set` is `yarn set version`.
        "set" if program != "yarn" => Some("set"),
        _ if program == "npm" && word.len() >= 2 && "config".starts_with(word) => Some("config"),
        _ => None,
    }
}

/// Whether `npm config set` may set the key of `setting` (`key=value` or `key`): a registry, an
/// auth token (`//host/:_authToken`) or a setting that runs nothing.
fn npm_key(setting: &str) -> bool {
    let key = setting.split_once('=').map_or(setting, |(key, _)| key);
    key.starts_with("//")
        || (key.starts_with('@') && key.ends_with(":registry"))
        || listed(NPM_KEYS, key)
}

/// Whether apt's options run a program: `-c` (a configuration file) or an `-o` setting not on
/// [`APT_SETTINGS`].
fn apt(texts: &[&str]) -> bool {
    let mut index = 0;
    while let Some(text) = texts.get(index).copied() {
        index += 1;
        // apt compares long options in any case (`--Option`, `--Config-File=`).
        let folded = if text.starts_with("--") {
            text.to_ascii_lowercase()
        } else {
            text.to_string()
        };
        let setting = match folded.as_str() {
            "-o" | "--option" => {
                index += 1;
                texts.get(index - 1).copied().unwrap_or("")
            }
            folded if folded.starts_with("--option=") => &text["--option=".len()..],
            _ if text.starts_with("-o") => &text[2..],
            folded if text.starts_with("-c") || names(folded, "--config-file") => return true,
            _ => continue,
        };
        if !APT_SETTINGS.iter().any(|safe| setting.starts_with(safe)) {
            return true;
        }
    }
    false
}
