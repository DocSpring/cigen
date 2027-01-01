//! Files a step writes outside the project, carried into the job's later steps.
//!
//! A file in or under a temporary directory (`/tmp/junit.xml`, `/tmp/artifacts/`) and a log or
//! report directly in the home directory (`~/out.txt`) are the writes outside the project a step
//! may make with content cigen didn't see (`targets::outside_write`). Nothing reads them unless
//! pointed at them, so a later step that names one, other than to read or print it, is refused as
//! one that runs a file the step wrote is (`sh /tmp/build.log`, `apt-get -c /tmp/build.log`,
//! `APT_CONFIG=/tmp/build.log apt-get`): a project file copied there may name another that cigen
//! never sees. A copy or extraction into such a directory carries every name among its arguments,
//! the directory's and the sources' (`cp tools/x.sh /tmp/` carries `tmp` and `x.sh`), since the
//! files it makes there take their names. Carried names are matched as whole path components
//! (`names_written`), so a short one (`o`) refuses only a word holding it as a component.

use super::Parser;
use super::lex::Word;
use super::writers::Made;

pub(super) mod across;
mod archives;
pub(in crate::inputs) mod folders;
mod git_reads;
pub(super) mod targets;
pub(in crate::inputs) mod unseen;

/// What the steps read so far left for the ones after them: the names of files they wrote,
/// outside the project or in it (`carried`, #500), and the directories outside the project a
/// cache or an artifact restored into (`restored`).
#[derive(Default, Clone)]
pub(in crate::inputs) struct Carried {
    pub names: Vec<String>,
    pub restored: Vec<String>,
    /// An earlier step may have written anywhere outside the project, from files cigen can't
    /// name: an action it doesn't model (a third-party cache, a fork of `actions/cache`), a
    /// restore whose `path:` it can't place, or a CircleCI `restore_cache` or orb step. A later
    /// command naming a path outside the project makes the job always run (STATUS 58).
    pub foreign: bool,
    /// Project directories an artifact from this run downloaded into (`./`, `dist`): extracting
    /// an archive there writes what a needed job, whose hash is in this one's, put in it (#512).
    pub artifacts: Vec<String>,
    /// Temporary directories an artifact a needed job uploads was downloaded into, each ending
    /// in `/` (`/tmp/dist/`): a script run from one is the needed job's,
    /// whose hash is in this one's (#605).
    pub fetched: Vec<String>,
    /// An earlier step wrote a file cigen can't name (`curl -o "$OUT"`): every later step reads
    /// as one after a write it can't follow, as within one step (#500).
    pub unnamed: bool,
    /// An earlier step may have installed git hooks (`pre-commit install`, `npm ci` running
    /// husky): a later git command that runs hooks runs what cigen didn't see (#533).
    pub hooks: bool,
    /// The globs a `compgen -G` in the step lists, top-level or in a substitution: the step
    /// walk takes them as the step's inputs (`steps::text`).
    pub listed: Vec<String>,
    /// The packages a runner in the step runs that it fetches unless the project installed them
    /// (`npx eslint`, #715): the step walk refuses the step unless a `package.json` it may run
    /// under declares each.
    pub packages: Vec<super::writers::runners::Node>,
    /// The line of the first write cigen couldn't name (`unnamed`), as the error for a later
    /// step refused after it quotes it (#595).
    pub unnamed_line: Option<String>,
    /// The targets the step writes that climb above its directory (`cp a ../build/app`), each
    /// with the index of the move of the command that writes it: the step walk refuses the step
    /// when one leaves the project from a directory that command may run in (#551).
    pub climbs: Vec<(usize, Placed)>,
    /// Where each symbolic link the step makes with `ln -s` leads, as its directory joined to
    /// its text (`a/b/up/../outdir`): the step walk refuses a `..` in one after a link, which
    /// leads back from the link's target, not from its name (#551 review).
    pub links: Vec<String>,
    /// The links the step makes, named or copied, as written: links for the rest of the job.
    pub made: Vec<Made>,
    /// Every link the job made so far, as a lowercased project path: a path through one is refused.
    pub made_links: std::collections::BTreeSet<String>,
    /// A file an earlier step named mentions `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV`: a
    /// script it ran may have changed later steps' `PATH` or environment where cigen can't read
    /// it, so every later step reads as after an unseen write (#523).
    pub env_file: bool,
    /// An earlier command or step may have written into the project where cigen can't tell what:
    /// an action, a module's step, or a program whose writes cigen doesn't model (`aws s3 sync
    /// s3://b/ ci/`). Text a later step prints from a project file isn't seen then (#602).
    pub opaque: bool,
    /// What the step being read leaves for later steps itself, whatever earlier ones left: each
    /// step that leaves something is named where a later step is refused for it (#595).
    pub left: Left,
}

/// What one step leaves that refuses later steps (`Carried::left`).
#[derive(Default, Clone)]
pub(in crate::inputs) struct Left {
    /// It writes a file cigen can't name, at this line
    pub unnamed: bool,
    pub unnamed_line: Option<String>,
    /// It names a file that writes `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV`, reached
    /// through these files (`env_files::Scan::trail`, #658)
    pub env_file: bool,
    pub env_file_trail: Option<String>,
    /// It may install git hooks
    pub hooks: bool,
}

impl Left {
    /// What either left.
    pub fn merged(mut self, other: &Left) -> Left {
        self.unnamed |= other.unnamed;
        if self.unnamed_line.is_none() {
            self.unnamed_line = other.unnamed_line.clone();
        }
        self.env_file |= other.env_file;
        if self.env_file_trail.is_none() {
            self.env_file_trail = other.env_file_trail.clone();
        }
        self.hooks |= other.hooks;
        self
    }
}

/// What the step walk checks from each place the command at its index runs in
/// (`Carried::climbs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::inputs) enum Placed {
    /// A write target that climbs above the command's directory (`cp a ../build/app`, #551).
    Climb(String),
    /// A download's write target that climbs above the command's directory (`curl -o ../x.cfg`):
    /// what the server held can differ between runs with the same hash (#564).
    Fetched(String),
    /// A file the command writes into a system file as text cigen sees (`cat ci/hosts >>
    /// /etc/hosts`, #602): only a file the job's hash reads is seen.
    Text(String),
    /// A download's write target in or below the command's directory (`curl -o x`, `wget URL`'s
    /// `.`): outside the project only after a `cd` above its root, which the step walk sees
    /// (#738's review).
    Download(String),
    /// A script a shell runs (`sh tools/x.sh`, #622): one the job's hash doesn't read (outside
    /// the project, or one git doesn't track) may differ between runs with the same hash.
    Script(String),
    /// A path run as the command word (`./bin/x`, #622), checked as [`Placed::Script`] is.
    Ran(String),
    /// A program file `jq` reads (`jq -f ci/x.jq`, #1096): the step walk reads its text, and a
    /// module it may load (`import`, `include`), or a file it can't read, makes the job always
    /// run.
    JqProgram(String),
}

impl Placed {
    /// Whether it's a script the command runs ([`Placed::Script`], [`Placed::Ran`]).
    pub(super) fn is_script(&self) -> bool {
        matches!(self, Placed::Script(_) | Placed::Ran(_))
    }

    /// Whether it's checked where the command runs, so a function's is placed at each call: a
    /// script ([`Placed::is_script`]) or a `jq` program file.
    pub(super) fn placed_at_call(&self) -> bool {
        self.is_script() || matches!(self, Placed::JqProgram(_))
    }
}

/// Why writes in `climbs` (#551) that can't be placed are refused: a download's never is set
/// aside.
pub(super) fn climbs_why(climbs: &[(usize, Placed)]) -> super::why::Why {
    match (climbs.iter()).any(|(_, placed)| matches!(placed, Placed::Fetched(_))) {
        true => super::why::Why::DownloadOutside,
        false => super::why::Why::SystemSettings,
    }
}

impl Parser<'_> {
    /// Notes the file `word` names (`path`, when cigen can name it) if it's outside the project
    /// and not a device or one of GitHub's files.
    pub(super) fn note_outside(&mut self, word: &Word, path: Option<&str>) {
        let Some(path) = path else {
            return;
        };
        if super::written::runner_target(word)
            || super::targets::device(path)
            || !path.starts_with(['/', '~', '$'])
        {
            return;
        }
        self.carry(path);
    }

    /// Carries `path`'s last name (`/tmp/` carries `tmp`, `$RUNNER_TEMP/x.log` carries `x.log`).
    fn carry(&mut self, path: &str) {
        let name = component(path.rsplit('/').find(|part| !part.is_empty()).unwrap_or(""));
        let names = std::iter::once(name.to_string()).chain(folders::folders(path));
        for name in names {
            if !name.is_empty() && !self.outside.contains(&name) {
                self.outside.push(name);
            }
        }
    }

    /// Notes the files outside the project among the `args` of a copy or an extraction by
    /// `program`: when any is, every name among them, the sources' too, since the copies take
    /// their names.
    pub(super) fn note_outside_args(&mut self, program: &str, args: &[Word]) {
        let named: Vec<(&Word, &str, Option<String>)> = targets::paths(program, args)
            .into_iter()
            .map(|(word, text)| (word, text, self.named(word, text)))
            .collect();
        let outside = named.iter().any(|(word, _, path)| {
            !super::written::runner_target(word)
                && path
                    .as_deref()
                    .is_some_and(|path| path.starts_with(['/', '~', '$']))
        });
        if outside {
            for (_, text, _) in named {
                self.carry(text);
            }
        }
    }

    /// Whether `part` of a word holds a carried name as one of its path components.
    pub(super) fn names_carried(&self, part: &str) -> bool {
        part.split('/')
            .map(component)
            .any(|piece| !piece.is_empty() && self.carried.iter().any(|name| name == piece))
    }

    /// Whether the command `name` with `args` runs, as its program or as the script a shell or
    /// interpreter runs, a file this step or an earlier one wrote by that name (`./gen.sh`,
    /// `sh tools/dl.sh`): a run cigen knows of, of what it never saw.
    pub(super) fn runs_written_script(&self, name: &str, args: &[Word]) -> bool {
        let script = if name.contains('/') {
            Some(name)
        } else if super::programs::is_shell(name) || RUN_SCRIPTS.contains(&name) {
            (args.iter().map(|word| word.text.as_str())).find(|text| !text.starts_with('-'))
        } else {
            None
        };
        script.is_some_and(|path| {
            let path = path.trim_matches(['"', '\'']);
            let file = super::written::file_name(path);
            !file.is_empty() && (self.written.iter().chain(&self.carried)).any(|name| name == file)
        })
    }

    /// Whether the command with `words` writes a line naming a file the step or an earlier one
    /// wrote into a file that sets later steps' environment (`echo APT_CONFIG=/tmp/x.log >>
    /// "$GITHUB_ENV"`): every later program then reads it.
    pub(super) fn exports_written(
        &self,
        words: &[Word],
        redirects: &[super::lex::Redirect],
    ) -> bool {
        redirects
            .iter()
            .any(|r| super::env_files::mentions(&r.target.text))
            && words.iter().any(|word| self.names_written(&word.text))
    }
}

/// The path an argument may name, read widely: the word itself, a long option's value
/// (`--target-directory=/tmp/d`) or a short cluster's from its first `/`, `~` or `$`
/// (`-rt/tmp/d`, `-C$RUNNER_TEMP/u`). `None` for an option with no path in it. Programs
/// [`targets`] knows read their options exactly instead.
pub(super) fn path_text(text: &str) -> Option<&str> {
    if text.starts_with("--") {
        // A directory option's value, any other's only when it's a path outside the project
        // (`--exclude=*.tmp` names no file).
        let (name, value) = text.split_once('=')?;
        let directory = name.len() > 4
            && ["--target-directory", "--directory"]
                .iter()
                .any(|option| option.starts_with(name));
        return (directory
            || value
                .trim_start_matches(['"', '\''])
                .starts_with(['/', '~', '$']))
        .then_some(value);
    }
    if text.starts_with('-') {
        return text.find(['/', '~', '$']).map(|at| &text[at..]);
    }
    Some(text)
}

/// Where a temporary directory starts, in the spellings a step may use for it.
const TEMPORARY: &[&str] = &[
    "/tmp/",
    "/var/tmp/",
    "/private/tmp/",
    "/dev/shm/",
    "/__w/_temp/",
    "$RUNNER_TEMP",
    "${RUNNER_TEMP}",
    "$TMPDIR",
    "${TMPDIR}",
];

/// Programs whose first argument that isn't an option is a script they run.
const RUN_SCRIPTS: &[&str] = &[
    ".", "source", "exec", "python", "python3", "node", "ruby", "perl", "php", "Rscript", "lua",
];

/// Whether the command `name` with `args` runs a script from a temporary directory: the command
/// itself, or the script a shell or interpreter runs (`sh /tmp/d/x`, `bash --rcfile=/tmp/r`,
/// `sudo python3 $RUNNER_TEMP/x.py`). An earlier step, an `actions/cache` or a downloaded
/// artifact may have filled it from project files cigen can't name, so their edits must move
/// the hash, and can't.
pub(super) fn runs_temporary(name: &str, args: &[Word], fetched: &[String]) -> bool {
    let temporary = |text: &str| {
        let text = text.trim_matches(['"', '\'']);
        (text == "/tmp" || TEMPORARY.iter().any(|temp| text.starts_with(temp)))
            && !in_fetched(text, fetched)
    };
    if temporary(name) {
        return true;
    }
    let words: Vec<&str> = std::iter::once(name)
        .chain(args.iter().map(|word| word.text.as_str()))
        .collect();
    let Some(runner) = words.iter().position(|word| {
        !word.contains('/') && (super::programs::is_shell(word) || RUN_SCRIPTS.contains(word))
    }) else {
        return false;
    };
    for word in &words[runner + 1..] {
        if !word.starts_with('-') {
            return temporary(word);
        }
        if path_text(word).is_some_and(temporary) {
            return true;
        }
    }
    false
}

/// Programs' own directories in a runner image, which no cache or action restores into, and the
/// devices a command names for its input or output.
const SYSTEM: &[&str] = &[
    "/usr/bin/",
    "/usr/sbin/",
    "/bin/",
    "/sbin/",
    "/dev/null",
    "/dev/stdin",
    "/dev/stdout",
    "/dev/stderr",
    "/dev/fd/",
];

/// Utilities that never run their operands, so a path outside the project they name is a file
/// they copy, move, list or print, never one they run. Not `tar` (`-I prog`, `--to-command`,
/// `--checkpoint-action=exec=`) nor `install` (`--strip-program`), which may run one.
const UTILITIES: &[&str] = &[
    "mkdir", "cp", "mv", "rm", "ln", "chmod", "chown", "touch", "ls", "cat", "echo", "printf",
    "test", "[", "tee", "unzip",
];

/// Whether the command `name` with `args` may run something by a path outside the project: the
/// program itself, past any wrapper (`sudo /opt/d/x`), or any word it's given, an option's value
/// included (`tsx /opt/d/x.ts`, `node -r /opt/d/hook.js app.js`, `make -f ~/d/Makefile`), unless
/// the program is one of the [`UTILITIES`] (`sudo mkdir -p ~/.ssh`). Outside is from `/` other
/// than the [`SYSTEM`] paths, from `~`, a drive, or a variable other than the workspace's. After
/// a step that may have written anywhere outside the project, what's there may hold what it wrote
/// (`Carried::foreign`, STATUS 58), and cigen can't tell which commands run what they name.
pub(super) fn runs_outside(name: &str, args: &[Word], rules: &super::super::Rules) -> bool {
    let outside = |text: &str| {
        let text = rules.rooted(text.trim_matches(['"', '\'']));
        let mut chars = text.chars();
        let drive = chars
            .next()
            .is_some_and(|letter| letter.is_ascii_alphabetic())
            && chars.next() == Some(':');
        !text.starts_with(super::super::ROOT)
            && (text.starts_with(['/', '~', '$']) || drive)
            && !SYSTEM.iter().any(|system| text.starts_with(system))
    };
    let (program, rest) = super::unwrap::unwrapped(name, args).unwrap_or((name, args));
    // The wrapped program's word, as written (`unwrapped` gives its base name): the one before
    // its arguments.
    let at = args.len() - rest.len();
    let written = at.checked_sub(1).and_then(|at| args.get(at));
    if outside(name) || written.is_some_and(|word| outside(&word.text)) {
        return true;
    }
    if UTILITIES.contains(&super::unwrap::base(program)) {
        return false;
    }
    rest.iter().any(|word| {
        let text = word.text.as_str();
        // The word (`path_text` gives it whole, or a short option's from its first `/`, `~` or
        // `$`, as in `-I/opt/d`), or its value after `=` (`--rcfile=~/d/rc`, `FOO=/opt/d`).
        let value = text.split_once('=').map(|(_, value)| value);
        path_text(text).is_some_and(outside) || value.is_some_and(outside)
    })
}

/// A path component without the `$` and braces a variable is spelled with (`${RUNNER_TEMP}`).
fn component(part: &str) -> &str {
    part.trim_matches(['$', '{', '}', '"', '\''])
}

/// Whether `path` names a file under one of the `fetched` directories (`Carried::fetched`), with
/// nothing in it that can lead elsewhere: no `..`, expansion, glob or escape after the
/// directory.
fn in_fetched(path: &str, fetched: &[String]) -> bool {
    fetched.iter().any(|dir| {
        path.strip_prefix(dir.as_str()).is_some_and(|rest| {
            !rest.is_empty()
                && !rest.contains(['$', '`', '\\', '*', '?', '[', '{', '~', '\'', '"'])
                && rest
                    .split('/')
                    .all(|part| !part.is_empty() && part != ".." && part != ".")
        })
    })
}
