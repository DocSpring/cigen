//! What a few programs do with their arguments, past the inverted rule (`expansions`): options
//! that run a program (`sort --compress-program`, `find -exec`), runners fed a list
//! (`xargs`, `run-parts`, `parallel`), arithmetic a test or `printf -v` evaluates, text a shell
//! runs with `-c`, and the short allow-list of programs whose arguments never name a script, so
//! a value cigen can't see may stand among them (`cargo build --target "$TARGET"`).

use super::Refusal;
use super::deletes;
use super::expansions;
use super::lex::Word;
use crate::inputs::paths::strict::why::Why;

/// Shells whose `-c` text is a script of its own.
const SHELLS: &[&str] = &["sh", "bash", "dash", "zsh", "ksh", "mksh", "ash"];

/// Whether `name` is a shell, whose `-c` text [`shell_text`] reads.
pub(super) fn is_shell(name: &str) -> bool {
    SHELLS.contains(&name)
}

/// Programs on the allow-list (`takes_unseen`), and `xargs`: a function by one of these names
/// would run in its place, as one named like a command that runs nothing would.
const ALLOWED: &[&str] = &[
    "xargs", "cargo", "go", "rustup", "curl", "docker", "podman", "git", "xcrun",
];

/// `xcrun simctl`'s subcommands that take only device IDs, names and flags (#1109). Every other
/// `xcrun` tool may run or read a repository file (`xcrun swift run.swift`, `xcrun clang`).
const SIMCTL_DEVICES: &[&str] = &["boot", "bootstatus", "shutdown", "erase", "list"];

/// Programs that run what they're handed, checked wherever they stand in a command, so a wrapper
/// (`env`, `timeout 9`, `nohup`, `stdbuf -oL`) doesn't hide them.
const RUNNERS: &[&str] = &["sort", "find", "run-parts", "parallel", "xargs"];

/// Comparisons `[[` reads as arithmetic, which evaluates a value's array subscripts and so its
/// command substitutions (`S='x[$(sh run.sh)]'; [[ $S -eq 0 ]]`).
const ARITHMETIC: &[&str] = &["-eq", "-ne", "-lt", "-le", "-gt", "-ge", "-v"];

/// Cargo's subcommands that build, check, test or format, and the options whose value may be
/// one cigen can't see: none names a manifest, configuration, directory or program. Not
/// `--target-dir`, whose build output may land somewhere else on each run (#616).
const CARGO: &[&str] = &["build", "test", "check", "clippy", "fmt", "doc"];
const CARGO_VALUES: &[&str] = &[
    "--target",
    "--features",
    "-F",
    "-p",
    "--package",
    "-j",
    "--jobs",
    "--bin",
    "--test",
    "--example",
    "--bench",
    "--profile",
    "--message-format",
    "--color",
];

/// A Docker build's options whose value may be one cigen can't see (a tag with the commit,
/// `--build-arg A="$X"`): none names a file, a directory or a program. Not `-f`, `--file`, the
/// context, `--build-context`, `--secret`, `--ssh`, `--iidfile`, `--metadata-file` or `-o`,
/// which name what the build reads or writes (#552).
const DOCKER_BUILD_VALUES: &[&str] = &[
    "-t",
    "--tag",
    "--build-arg",
    "--label",
    "--platform",
    "--target",
    "--cache-from",
    "--cache-to",
    "--progress",
];

/// `go test` and `go build` options whose value may be one cigen can't see. Not `-exec`,
/// `-toolexec`, `-overlay`, `-modfile`, `-C` or the flags passed on to tools (`-ldflags`,
/// `-gcflags`, `-asmflags`, `-gccgoflags`), which can run a program or read the build from
/// elsewhere, and not `-o`, whose output may land somewhere else on each run (#616). Go reads
/// `--x` as `-x`.
const GO_VALUES: &[&str] = &["-run", "-skip", "-tags", "-count", "-timeout", "-bench"];

/// Refuses what `name` does with `args` that runs a script cigen can't follow, before the rule
/// about values cigen can't see. `unseen` tells whether a word holds one.
pub(super) fn check(
    name: &str,
    args: &[Word],
    at: usize,
    unseen: &dyn Fn(&Word) -> bool,
    after_find: bool,
) -> Result<(), Refusal> {
    let texts = || args.iter().map(|word| word.text.as_str());
    // A runner after a wrapper (`env find … -exec`, `timeout 9 run-parts`), checked as if it
    // were the command.
    if !expansions::reads_without_running(name) {
        for (index, word) in args.iter().enumerate() {
            let base = word.text.rsplit('/').next().unwrap_or(&word.text);
            // `find -name xargs` names a file, and runs nothing.
            if name == "find" && deletes::quoted_pattern(args, index) {
                continue;
            }
            if RUNNERS.contains(&base) {
                check(base, &args[index + 1..], at, unseen, after_find)?;
            }
        }
    }
    match name {
        // GNU takes any unambiguous abbreviation of `--compress-program`.
        "sort" if texts().any(|text| text.starts_with("--co")) => Err((Why::SortRuns, at)),
        // A module jq loads isn't followed, so it isn't hashed (#1096).
        _ if super::jq_modules::refused(name, args, unseen) => Err((Why::JqModule, at)),
        // The file it names is seen, but not the `.sum` beside it, which the go command reads
        // too (`-modfile=ci/go.mod` reads `ci/go.sum`). Go reads `--x` as `-x`.
        "go" if texts().any(|text| {
            let option = text.strip_prefix("--").or(text.strip_prefix('-'));
            option.is_some_and(|option| option == "modfile" || option.starts_with("modfile="))
        }) =>
        {
            Err((Why::GoModfile, at))
        }
        // `find … -exec rm {} +` deletes what it finds, inside where it starts (#434).
        "find"
            if texts().any(|text| matches!(text, "-exec" | "-execdir" | "-ok" | "-okdir"))
                && !deletes::confined_find(args) =>
        {
            Err((Why::FindRuns, at))
        }
        // `-delete` keeps to the same shape: from `/`, `..` or through a link it reaches past
        // where `find` starts (#478 review round 2).
        "find" if texts().any(|text| text == "-delete") && !deletes::confined_find(args) => {
            Err((Why::FindDeletesUnconfined, at))
        }
        "run-parts" | "parallel" => Err((Why::ScriptList, at)),
        // `find … -print0 | xargs -0 rm` deletes only what a confined `find` printed (#434).
        "xargs" if !xargs_fixed(args) && !(after_find && deletes::xargs_removes(args)) => {
            Err((Why::XargsRuns, at))
        }
        "[[" if texts().any(|text| ARITHMETIC.contains(&text)) && args.iter().any(unseen) => {
            Err((Why::ArithmeticUnseen, at))
        }
        "test" | "[" if texts().any(|text| text == "-v") && args.iter().any(unseen) => {
            Err((Why::ArithmeticUnseen, at))
        }
        "printf" if texts().any(|text| text.starts_with("-v")) && args.iter().any(unseen) => {
            Err((Why::ArithmeticUnseen, at))
        }
        // A target cigen can't see may be a script a later command runs; GitHub's own step
        // files never are. A literal path under `$RUNNER_TEMP` is named like a redirection's
        // target, and carried to later steps (`written`), which may not run it.
        "tee"
            if args.iter().any(|word| {
                unseen(word) && !runner_file(word) && !super::proven::temporary_path(word)
            }) =>
        {
            Err((Why::TeeUnseen, at))
        }
        // An integer variable's every assignment is arithmetic (`declare -i n; n=$S`).
        "declare" | "typeset" | "local"
            if texts().any(|text| text.starts_with('-') && text.contains('i')) =>
        {
            Err((Why::Integer, at))
        }
        _ if !shell_text_is_plain(name, args) => Err((Why::ShellText, at)),
        _ => Ok(()),
    }
}

/// Whether `xargs` has the one form read: `xargs [-0] [-r] [-n N] rustfmt …`. Any other option
/// may take a value cigen would read as the program (`xargs -tI rustfmt sh`).
fn xargs_fixed(args: &[Word]) -> bool {
    let mut rest = args.iter().map(|word| word.text.as_str());
    while let Some(text) = rest.next() {
        let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        match text {
            "-0" | "-r" => {}
            "-n" if rest.next().is_some_and(number) => {}
            _ if text.strip_prefix("-n").is_some_and(number) => {}
            _ => return text == "rustfmt",
        }
    }
    false
}

/// Whether the text after a shell's `-c` (`bash -c '…'`, `timeout 5 sh -ec '…'`) holds only
/// words the shell reads as cigen sees them: no quotes, escapes, globs, braces or expansions,
/// which would join or build a path inside that shell (`sh -c "sh run_''me.sh"`).
fn shell_text_is_plain(name: &str, args: &[Word]) -> bool {
    shell_text(name, args).is_none_or(|script| {
        // A `$` there is a value cigen can't see, refused on its own.
        script.contains(['$', '`']) || !script.contains(['\'', '"', '\\', '*', '?', '[', '{', '}'])
    })
}

/// The text a shell among `name` and `args` runs with `-c`: the first word after the option
/// that isn't an option itself (`sh -c -- '…'`, `bash -c -x '…'`).
pub(super) fn shell_text<'a>(name: &'a str, args: &'a [Word]) -> Option<&'a str> {
    let all: Vec<&str> = std::iter::once(name)
        .chain(args.iter().map(|word| word.text.as_str()))
        .collect();
    let shell = all
        .iter()
        .position(|text| SHELLS.contains(&text.rsplit('/').next().unwrap_or(text)))?;
    let mut rest = all[shell + 1..].iter();
    while let Some(text) = rest.next() {
        let flags = text
            .strip_prefix('-')
            .filter(|flags| !flags.starts_with('-'));
        if flags.is_some_and(|flags| flags.contains('c')) {
            while let Some(text) = rest.next() {
                match *text {
                    "--" => return rest.next().copied(),
                    "-o" | "+o" | "-O" | "+O" => {
                        rest.next();
                    }
                    _ if text.starts_with(['-', '+']) => {}
                    _ => return Some(text),
                }
            }
            return None;
        }
    }
    None
}

/// Whether `name` with `args` is on the allow-list of programs whose arguments never name a
/// script, so a value cigen can't see (`unseen`) may stand among them: only quoted, and only as
/// the value of a named harmless option (`--target "$T"`, `--features="$F"`), or, for `rustup
/// target add`, `git ls-files` and `docker push`, as a quoted argument. Never as an option or a positional
/// argument elsewhere (`F=--config; cargo build $F …`), and never unquoted, where it splits.
pub(super) fn takes_unseen(name: &str, args: &[Word], unseen: &dyn Fn(&Word) -> bool) -> bool {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    let rustup_add = matches!(texts.as_slice(), ["target" | "component", "add", ..]);
    let login = texts.first() == Some(&"login") && texts.contains(&"--password-stdin");
    // `docker build`, or `docker buildx|image|builder build` (`podman` the same).
    let build_lead = match texts.as_slice() {
        ["build", ..] => Some(1),
        ["buildx" | "image" | "builder", "build", ..] => Some(2),
        _ => None,
    };
    // `docker push` or `docker image push`: its argument is an image reference, and none of its
    // options names a file or a directory. Only push: `docker tag "$X" app:test` would give an
    // image cigen can't see a literal name a later `docker run` or `FROM` reads, and podman's
    // push takes files (`--digestfile`) and local destinations (`dir:`).
    let push_lead = match texts.as_slice() {
        ["push", ..] => Some(1),
        ["image", "push", ..] => Some(2),
        _ => None,
    };
    // The leading words the program is matched on, the options that may take an unseen value,
    // and whether a quoted unseen argument may stand alone.
    let (lead, options, alone): (usize, &[&str], bool) = match (name, texts.first().copied()) {
        ("cargo", Some(sub)) if CARGO.contains(&sub) => (1, CARGO_VALUES, false),
        ("go", Some("test" | "build")) => (1, GO_VALUES, false),
        ("rustup", _) if rustup_add => (2, &[], true),
        ("curl", _) => (0, &["-H", "--header", "-o", "--output"], false),
        ("docker", _) if login => (1, &["-u", "--username"], false),
        ("docker" | "podman", _) if build_lead.is_some() => {
            (build_lead.unwrap_or(1), DOCKER_BUILD_VALUES, false)
        }
        ("docker", _) if push_lead.is_some() => (push_lead.unwrap_or(1), &[], true),
        ("git", Some("ls-files")) => (1, &[], true),
        ("xcrun", Some("simctl"))
            if texts.get(1).is_some_and(|sub| SIMCTL_DEVICES.contains(sub)) =>
        {
            (2, &[], true)
        }
        _ => return false,
    };
    // Go reads `--x` as `-x`.
    let option = |text: &str| {
        let text = if name == "go" {
            text.strip_prefix('-')
                .filter(|t| t.starts_with('-'))
                .unwrap_or(text)
        } else {
            text
        };
        options.contains(&text)
    };
    // Build output may go to a literal path under `$RUNNER_TEMP`, the same place on each run;
    // any other value may name another place each time (#616).
    let outputs: &[&str] = match name {
        "cargo" => &["--target-dir"],
        "go" => &["-o", "--o"],
        _ => &[],
    };
    args.iter().enumerate().all(|(index, word)| {
        if !unseen(word) {
            return true;
        }
        if index < lead || word.split {
            return false;
        }
        // A word that expands never equals an option's name, so only a written option counts.
        let after_option = index > lead && option(texts[index - 1]);
        let first = word.expansions.first().map_or(0, |range| range.start);
        let joined = (word.text[..first].split_once('=')).is_some_and(|(name, _)| option(name));
        let output = index > lead
            && outputs.contains(&texts[index - 1])
            && super::proven::temporary_path(word);
        after_option || joined || output || (alone && !word.text[..first].starts_with('-'))
    })
}

/// Whether `name` with `args` may take what a pipe hands it: one that reads without running
/// anything, `xargs rustfmt` (`check` refuses any other form), and `docker login
/// --password-stdin`, which reads a password.
pub(super) fn reads_piped(name: &str, args: &[Word]) -> bool {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    expansions::reads_without_running(name)
        || hashes_piped(name, args)
        || name == "xargs"
        || (name == "docker"
            && texts.first() == Some(&"login")
            && texts.contains(&"--password-stdin"))
}

/// Checksum tools that print a digest of what they read and run none of it (#771).
const CHECKSUMS: &[&str] = &[
    "sha1sum",
    "sha224sum",
    "sha256sum",
    "sha384sum",
    "sha512sum",
    "md5sum",
    "b2sum",
    "cksum",
    "shasum",
];

/// `shasum -a`'s algorithms.
const SHASUM_BITS: &[&str] = &["1", "224", "256", "384", "512", "512224", "512256"];

/// Whether `name` with `args` hashes what a pipe hands it and opens nothing else: a checksum tool
/// with no argument, or `shasum -a <bits>` (#771). With `-c`/`--check` it reads file names from
/// the pipe and opens those files, which may not be in the job's hash, so it's refused (as is a
/// file argument, or any flag not named here, which may do the same); `checksums::check` says why.
fn hashes_piped(name: &str, args: &[Word]) -> bool {
    if !CHECKSUMS.contains(&name) {
        return false;
    }
    let plain = |word: &Word| word.expansions.is_empty() && !word.glob && !word.braced;
    match args {
        [] => true,
        [flag, bits] if name == "shasum" => {
            plain(flag)
                && plain(bits)
                && flag.text == "-a"
                && SHASUM_BITS.contains(&bits.text.as_str())
        }
        _ => false,
    }
}

/// Whether a function named `name` would stand in for a command cigen trusts: one that runs
/// nothing, a filter, `xargs` or a program on the allow-list.
pub(super) fn trusted(name: &str) -> bool {
    expansions::reads_without_running(name) || ALLOWED.contains(&name)
}

/// Whether `word` is one of the files GitHub gives a step for its summary and outputs, quoted.
pub(super) fn runner_file(word: &Word) -> bool {
    !word.split
        && word.expansions.len() == 1
        && ["GITHUB_STEP_SUMMARY", "GITHUB_OUTPUT", "GITHUB_STATE"]
            .iter()
            .any(|name| word.text == format!("${name}") || word.text == format!("${{{name}}}"))
}
