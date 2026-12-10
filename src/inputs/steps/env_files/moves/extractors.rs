//! Archive extractors (#556 round 11): their `-C`/`--directory` names where they unpack, and they
//! read only the archive, never a task runner's files or a script there. So a computed value
//! there doesn't refuse, as long as the name is the system's program: bare or by a system path,
//! in a text that can't make it another (a function, an alias, `eval`, `source` or `.`, `hash
//! -p`, `enable`), with no change to `PATH` before it, or anywhere in a text that loops.

use once_cell::sync::Lazy;
use regex::Regex;

/// The extractors.
const EXTRACTORS: &[&str] = &["tar", "gtar", "bsdtar"];

/// Where a system program lives: an extractor named by any other path may be the project's own.
const SYSTEM_DIRS: &[&str] = &[
    "/bin/",
    "/usr/bin/",
    "/usr/local/bin/",
    "/sbin/",
    "/usr/sbin/",
];

/// What may make a name other than the system's program: a function or alias, `eval`, `source`
/// or `.` of another file, bash's `hash -p` and `enable` (#556 round 11).
static REDEFINES: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?m)(?:^|[\s;&|({`])(?:function\s|alias\s|eval\s|source\s|\.\s|enable\s|hash\s+-\S*p)|[A-Za-z0-9_.:-]\s*\(\s*\)",
    )
    .expect("a valid regex")
});

/// A change to `PATH`: any bare `PATH` word (an assignment, `export PATH`, `read PATH`,
/// `printf -v PATH`, `declare PATH`), since only `$PATH` and `${PATH}` read it, or a
/// `$GITHUB_PATH` write.
static PATH_CHANGE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:^|[^A-Za-z0-9_$\{])PATH(?:[^A-Za-z0-9_]|$)|GITHUB_PATH").expect("a valid regex")
});

/// A loop keyword in command position, after any of `!`, `time`, `{`, `(`, `do`, `then`,
/// `else` and `elif`: a command later in the text may run before an earlier one again.
static LOOP: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?m)(?:^|[;&|(){}]|\b(?:do|then|else|elif)\b)\s*(?:(?:!|time|\{|\()\s*)*(?:for\s+[A-Za-z_][A-Za-z0-9_]*\s*(?:\sin\b|;|\n|do\b)|(?:while|until|select)\s)",
    )
    .expect("a valid regex")
});

/// Whether `word` names an extractor: bare or by a system path (never `./tar` or `bin/tar`).
pub(super) fn named(word: &str) -> bool {
    let (dir, name) = word.rsplit_once('/').unwrap_or(("", word));
    EXTRACTORS.contains(&name)
        && (dir.is_empty() || SYSTEM_DIRS.contains(&format!("{dir}/").as_str()))
}

/// What in a text may make an extractor's name another program.
pub(super) struct Redefinitions {
    redefines: bool,
    /// Where it changes `PATH`, outside comments.
    changes: Vec<usize>,
    looped: bool,
}

impl Redefinitions {
    pub(super) fn read(text: &str) -> Self {
        let changes = (PATH_CHANGE.find_iter(text))
            .map(|found| found.start())
            .filter(|at| !in_comment(text, *at))
            .collect();
        Self {
            redefines: REDEFINES.is_match(text),
            changes,
            looped: (LOOP.find_iter(text)).any(|found| !in_comment(text, found.start())),
        }
    }

    /// Whether an extractor in the command ending at `end` is the system's: a `PATH` change
    /// after it, outside a loop, can't change which program it runs.
    pub(super) fn allow(&self, end: usize) -> bool {
        !self.redefines
            && if self.looped {
                self.changes.is_empty()
            } else {
                self.changes.iter().all(|at| *at >= end)
            }
    }
}

/// Whether `at` in `text` is inside a shell comment (after a `#` that starts a word).
fn in_comment(text: &str, at: usize) -> bool {
    let line = &text[text[..at].rfind('\n').map_or(0, |start| start + 1)..at];
    line.trim_start().starts_with('#') || line.contains(" #") || line.contains("\t#")
}
