//! What a few programs do with their arguments, past the inverted rule (`expansions`): options
//! that run a program (`sort --compress-program`, `find -exec`), runners fed a list
//! (`xargs`, `run-parts`, `parallel`), arithmetic a test or `printf -v` evaluates, text a shell
//! runs with `-c`, and the short allow-list of programs whose arguments never name a script, so
//! a value cigen can't see may stand among them (`cargo build --target "$TARGET"`).

use super::Refusal;
use super::expansions;
use super::lex::Word;

/// Shells whose `-c` text is a script of its own.
const SHELLS: &[&str] = &["sh", "bash", "dash", "zsh", "ksh", "mksh", "ash"];

/// Programs `xargs` may run on what it reads: none runs a script it's handed.
const XARGS_PROGRAMS: &[&str] = &["rustfmt", "echo", "printf", "rm", "mkdir", "touch"];

/// Comparisons `[[` reads as arithmetic, which evaluates a value's array subscripts and so its
/// command substitutions (`S='x[$(sh run.sh)]'; [[ $S -eq 0 ]]`).
const ARITHMETIC: &[&str] = &["-eq", "-ne", "-lt", "-le", "-gt", "-ge", "-v"];

/// Cargo's subcommands that build, check, test or format, and the options among them that point
/// cargo at another manifest, configuration or directory.
const CARGO: &[&str] = &["build", "test", "check", "clippy", "fmt", "doc"];
const CARGO_ELSEWHERE: &[&str] = &["--manifest-path", "--config", "-C", "-Z"];

/// `go` options that run a program or read the build from somewhere else.
const GO_ELSEWHERE: &[&str] = &[
    "-exec",
    "-toolexec",
    "-overlay",
    "-modfile",
    "-C",
    "-pkgdir",
];

/// Refuses what `name` does with `args` that runs a script cigen can't follow, before the rule
/// about values cigen can't see. `unseen` tells whether a word holds one.
pub(super) fn check(
    name: &str,
    args: &[Word],
    at: usize,
    unseen: &dyn Fn(&Word) -> bool,
) -> Result<(), Refusal> {
    let texts = || args.iter().map(|word| word.text.as_str());
    match name {
        // GNU takes any unambiguous abbreviation of `--compress-program`.
        "sort" if texts().any(|text| text.starts_with("--co")) => {
            Err(("a `sort` option that runs a program", at))
        }
        "find" if texts().any(|text| matches!(text, "-exec" | "-execdir" | "-ok" | "-okdir")) => {
            Err(("`find` running a program on what it finds", at))
        }
        "run-parts" | "parallel" => Err(("a program that runs a list of scripts", at)),
        "xargs" if !xargs_program(args).is_some_and(|p| XARGS_PROGRAMS.contains(&p)) => {
            Err(("`xargs` running a program that may run what it reads", at))
        }
        "[[" if texts().any(|text| ARITHMETIC.contains(&text)) && args.iter().any(unseen) => {
            Err(("arithmetic on a value cigen can't see", at))
        }
        "test" | "[" if texts().any(|text| text == "-v") && args.iter().any(unseen) => {
            Err(("arithmetic on a value cigen can't see", at))
        }
        "printf" if texts().any(|text| text.starts_with("-v")) && args.iter().any(unseen) => {
            Err(("arithmetic on a value cigen can't see", at))
        }
        _ if !shell_text_is_plain(name, args) => {
            Err(("text a shell runs that cigen can't read", at))
        }
        _ => Ok(()),
    }
}

/// The program `xargs` runs, after its options: `echo` when there's none.
fn xargs_program(args: &[Word]) -> Option<&str> {
    let mut rest = args.iter().map(|word| word.text.as_str());
    while let Some(text) = rest.next() {
        match text {
            // A list from a file (`-a`) is what the program reads, as from a pipe.
            "-a" | "--arg-file" | "-d" | "-E" | "-I" | "-L" | "-n" | "-P" | "-s" => {
                rest.next();
            }
            _ if text.starts_with('-') => {}
            _ => return Some(text),
        }
    }
    Some("echo")
}

/// Whether the text after a shell's `-c` (`bash -c '…'`, `timeout 5 sh -ec '…'`) holds only
/// words the shell reads as cigen sees them: no quotes, escapes, globs, braces or expansions,
/// which would join or build a path inside that shell (`sh -c "sh run_''me.sh"`).
fn shell_text_is_plain(name: &str, args: &[Word]) -> bool {
    let all: Vec<&str> = std::iter::once(name)
        .chain(args.iter().map(|word| word.text.as_str()))
        .collect();
    let Some(shell) = all
        .iter()
        .position(|text| SHELLS.contains(&text.rsplit('/').next().unwrap_or(text)))
    else {
        return true;
    };
    let mut rest = all[shell + 1..].iter();
    while let Some(text) = rest.next() {
        let flags = text
            .strip_prefix('-')
            .filter(|flags| !flags.starts_with('-'));
        if flags.is_some_and(|flags| flags.contains('c')) {
            return rest.next().is_none_or(|script| {
                // A `$` there is a value cigen can't see, refused on its own.
                script.contains(['$', '`'])
                    || !script.contains(['\'', '"', '\\', '*', '?', '[', '{', '}'])
            });
        }
    }
    true
}

/// Whether `name` with `args` is on the allow-list of programs whose arguments never name a
/// script, so a value cigen can't see may stand among them (`unseen`). Each excludes its forms
/// that run something else or read the build from elsewhere (`cargo run`, `--manifest-path
/// "$X"`, `go run`, `go test -exec`).
pub(super) fn takes_unseen(name: &str, args: &[Word], unseen: &dyn Fn(&Word) -> bool) -> bool {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    // An unseen word is allowed where `allowed(index)` says so; the program's first `lead`
    // words (its subcommand, matched as written above) hold none.
    let only = |lead: usize, allowed: &dyn Fn(usize) -> bool| {
        args.len() >= lead
            && (args.iter().enumerate()).all(|(index, word)| !unseen(word) || allowed(index))
    };
    let texts = &texts;
    let not_after =
        |options: &'static [&'static str]| move |index: usize| outside(texts, index, options);
    match (name, texts.first().copied()) {
        ("cargo", Some(sub)) if CARGO.contains(&sub) => only(1, &not_after(CARGO_ELSEWHERE)),
        ("go", Some("test" | "build")) => only(1, &not_after(GO_ELSEWHERE)),
        ("rustup", Some("target" | "component")) => {
            texts.get(1) == Some(&"add") && only(2, &|_| true)
        }
        ("curl", _) => only(0, &|index| {
            index > 0 && matches!(texts[index - 1], "-H" | "--header" | "-o" | "--output")
        }),
        ("docker", Some("login")) => {
            texts.contains(&"--password-stdin")
                && only(1, &|index| {
                    index > 0 && matches!(texts[index - 1], "-u" | "--username")
                })
        }
        ("git", Some("ls-files")) => only(1, &not_after(&["-C", "-c", "--exclude-from"])),
        _ => false,
    }
}

/// Whether `name` with `args` may take what a pipe hands it: one that reads without running
/// anything, `xargs` with a program that runs nothing it's handed (`check`), and `docker login
/// --password-stdin`, which reads a password.
pub(super) fn reads_piped(name: &str, args: &[Word]) -> bool {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    expansions::reads_without_running(name)
        || name == "xargs"
        || (name == "docker"
            && texts.first() == Some(&"login")
            && texts.contains(&"--password-stdin"))
}

/// Whether the word at `index` is neither one of `options` (`--config`, `--config=…`, `-Cdir`)
/// nor the value after one.
fn outside(texts: &[&str], index: usize, options: &[&str]) -> bool {
    let text = texts[index];
    let option = options.iter().any(|o| {
        text == *o || text.starts_with(&format!("{o}=")) || (o.len() == 2 && text.starts_with(o))
    });
    !option && !(index > 0 && options.contains(&texts[index - 1]))
}
