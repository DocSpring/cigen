//! The images a job's steps start containers from (#807): `docker run` and `docker create` (and
//! `container run|create`, or `podman` and `nerdctl`). A tag a registry can move (`ci:latest`,
//! `ci:3.4`) is hashed as the job's own image is, by the digest its registry gives now
//! (`crate::hashing::floating`), so the job reruns when the tag moves. `docker run` pulls a tag
//! it doesn't have, so a pull before it changes nothing.
//!
//! The image is the first word after the run's options, so each option must be one cigen knows:
//! one it doesn't may or may not take the next word as its value, and hashing the wrong word
//! would leave the image out. A run cigen can't read this way, and a reference with a value
//! cigen can't see (`ci:$TAG`), make the job always run, and strict reading refuses them.
//!
//! A run of the image a `docker build` earlier in the same script tagged with the same words
//! (`docker build -t "a:${H}" .` then `docker run "a:${H}"`, #933) runs that build's output,
//! though cigen can't see the variable's value: the build surely ran first ([`Order`]: not in
//! the background, a condition or a subshell), the run stands at the top level too, nothing
//! between them may set the variable ([`unseen_tag_holds`]), and the step sets no variable its
//! text doesn't show.
//!
//! The `FROM` of a Dockerfile a step builds is read in `dockerfile.rs`, and a compose file's
//! `image:` entries in `compose`. Not read: an image a script the step runs starts (STATUS.md).

use std::collections::BTreeSet;

use super::super::Walk;
use super::Tags;
use super::parse::{Build, build_in, without_redirections};
use super::tags;
use crate::hashing::floating::ImageRef;
use crate::inputs::paths::{SEPARATORS, UNREADABLE};

/// One container a script starts.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::inputs::steps) enum RunImage {
    /// The image's reference as written.
    Reference(String),
    /// A run cigen can't find the image of, and why.
    Unreadable(String),
}

/// A run's options that take no value (`--sig-proxy` takes one only as `--sig-proxy=false`).
const RUN_FLAGS: &[&str] = &[
    "--rm",
    "--detach",
    "--interactive",
    "--tty",
    "--privileged",
    "--init",
    "--read-only",
    "--publish-all",
    "--no-healthcheck",
    "--oom-kill-disable",
    "--quiet",
    "--help",
    "--disable-content-trust",
    "--sig-proxy",
    "--use-api-socket",
];

/// The short options that take no value, alone or together (`-dit`).
const SHORT_FLAGS: &str = "ditPq";

/// A run's options that take the next word as their value (`docker run --help`).
const RUN_VALUES: &[&str] = &[
    "--add-host",
    "--annotation",
    "--attach",
    "--blkio-weight",
    "--blkio-weight-device",
    "--cap-add",
    "--cap-drop",
    "--cgroup-parent",
    "--cgroupns",
    "--cidfile",
    "--cpu-period",
    "--cpu-quota",
    "--cpu-rt-period",
    "--cpu-rt-runtime",
    "--cpu-shares",
    "--cpus",
    "--cpuset-cpus",
    "--cpuset-mems",
    "--detach-keys",
    "--device",
    "--device-cgroup-rule",
    "--device-read-bps",
    "--device-read-iops",
    "--device-write-bps",
    "--device-write-iops",
    "--dns",
    "--dns-option",
    "--dns-search",
    "--domainname",
    "--entrypoint",
    "--env",
    "--env-file",
    "--expose",
    "--gpus",
    "--group-add",
    "--health-cmd",
    "--health-interval",
    "--health-retries",
    "--health-start-interval",
    "--health-start-period",
    "--health-timeout",
    "--hostname",
    "--ip",
    "--ip6",
    "--ipc",
    "--isolation",
    "--kernel-memory",
    "--label",
    "--label-file",
    "--link",
    "--link-local-ip",
    "--log-driver",
    "--log-opt",
    "--mac-address",
    "--memory",
    "--memory-reservation",
    "--memory-swap",
    "--memory-swappiness",
    "--mount",
    "--name",
    "--net",
    "--net-alias",
    "--network",
    "--network-alias",
    "--oom-score-adj",
    "--pid",
    "--pids-limit",
    "--platform",
    "--publish",
    "--pull",
    "--restart",
    "--runtime",
    "--security-opt",
    "--shm-size",
    "--stop-signal",
    "--stop-timeout",
    "--storage-opt",
    "--sysctl",
    "--tmpfs",
    "--ulimit",
    "--user",
    "--userns",
    "--uts",
    "--volume",
    "--volume-driver",
    "--volumes-from",
    "--workdir",
];

/// The short options that take a value: the rest of the word (`-eA=1`) or the next word.
const SHORT_VALUES: &str = "acehlmpuvw";

/// The image of every container `tokens` start, in order.
#[cfg(test)]
fn run_images(tokens: &[String]) -> Vec<RunImage> {
    tokens
        .split(|token| SEPARATORS.contains(&token.as_str()))
        .filter_map(|command| image_in(&without_redirections(command)))
        .collect()
}

/// `reference` as one name for the image whatever way it's written (`app` is
/// `registry-1.docker.io/library/app:latest`), or `None` for a digest or a name Docker wouldn't
/// read.
pub(super) fn same_image(reference: &str) -> Option<String> {
    let image = ImageRef::parse(reference).ok()??;
    Some(format!("{}/{}:{}", image.registry, image.name, image.tag))
}

/// Whether cigen sees all of `reference`: no expansion, command substitution or word it
/// couldn't read.
pub(in crate::inputs::steps) fn is_literal(reference: &str) -> bool {
    !reference.is_empty() && !reference.contains(['$', '`', UNREADABLE, '*', '?', '[', ' '])
}

/// The image of the container a command starts, wherever `docker`, `podman` or `nerdctl` stands
/// in it (after `sudo`, `env`, `timeout 9` and the like).
fn image_in(words: &[&str]) -> Option<RunImage> {
    for (index, word) in words.iter().enumerate() {
        let program = word.rsplit('/').next().unwrap_or(word);
        if !super::globals::is_tool(program) {
            continue;
        }
        let rest = &words[index + 1..];
        let args = match super::globals::after_globals(program, rest) {
            Ok(args) => args,
            // An option cigen doesn't know may hide the subcommand behind its value.
            Err(why) => {
                return rest
                    .iter()
                    .any(|word| matches!(*word, "run" | "create"))
                    .then(|| RunImage::Unreadable(format!("{why}, which may start a container")));
            }
        };
        if let ["run" | "create", tail @ ..] | ["container", "run" | "create", tail @ ..] = args {
            return Some(image(program, tail));
        }
    }
    None
}

/// The first word after a run's options.
fn image(program: &str, args: &[&str]) -> RunImage {
    match image_at(program, args) {
        Ok(index) => RunImage::Reference(args[index].to_string()),
        Err(why) => RunImage::Unreadable(why),
    }
}

/// The index in `args`, the words after `program` (`docker`, `podman` or `nerdctl`), of the
/// image a `run` or `create` starts, when cigen reads every option before it (#806).
pub(in crate::inputs) fn run_image_at(program: &str, args: &[&str]) -> Option<usize> {
    if !super::globals::is_tool(program) {
        return None;
    }
    let rest = super::globals::after_globals(program, args).ok()?;
    let skip = match rest {
        ["run" | "create", ..] => 1,
        ["container", "run" | "create", ..] => 2,
        _ => return None,
    };
    let at = args.len() - rest.len() + skip;
    image_at(program, &args[at..]).ok().map(|index| at + index)
}

/// The index of the first word after a run's options, or why cigen can't tell which it is.
fn image_at(program: &str, args: &[&str]) -> Result<usize, String> {
    let mut index = 0;
    while let Some(arg) = args.get(index).copied() {
        index += 1;
        if arg == "--" {
            break;
        }
        if !arg.starts_with('-') || arg == "-" {
            return Ok(index - 1);
        }
        let known = if let Some((name, _)) = arg.split_once('=').filter(|_| arg.starts_with("--")) {
            RUN_FLAGS.contains(&name) || RUN_VALUES.contains(&name)
        } else if arg.starts_with("--") {
            if RUN_VALUES.contains(&arg) {
                index += 1;
                true
            } else {
                RUN_FLAGS.contains(&arg)
            }
        } else {
            short(&arg[1..], &mut index)
        };
        if !known {
            return Err(format!(
                "`{program} run {arg}`, an option cigen doesn't know, so it can't tell which word is the image"
            ));
        }
    }
    match args.get(index) {
        Some(_) => Ok(index),
        None => Err(format!("`{program} run` with no image")),
    }
}

/// Short options, alone or together (`-it`, `-e A=1`, `-eA=1`, `-ite A=1`): whether cigen knows
/// them all, moving past the next word when the last one takes it as its value.
fn short(letters: &str, index: &mut usize) -> bool {
    for (at, letter) in letters.char_indices() {
        if SHORT_FLAGS.contains(letter) {
            continue;
        }
        if SHORT_VALUES.contains(letter) {
            if at + letter.len_utf8() == letters.len() {
                *index += 1;
            }
            return true;
        }
        return false;
    }
    !letters.is_empty()
}

impl Walk<'_> {
    /// The image of each container the script's words start: a whole reference goes in `images`
    /// for the hash; one cigen can't see, or a run it can't read, makes the job always run.
    ///
    /// A container started from an image a `docker build` earlier in the job tags runs the
    /// build's output, whose context and Dockerfile the job's hash covers already: it isn't
    /// looked up, as the registry has another image by that name or none. Only a build that
    /// surely ran first counts ([`Order`]): otherwise the run pulls the tag.
    pub(in crate::inputs::steps) fn docker_runs(&mut self, tokens: &[String], errexit: bool) {
        let all = self.command_values_marked(self.with_substitutions(tokens));
        // The script's own words, then the text of its `$( )` and `sh -c`, which run somewhere
        // in it: a build or tag there doesn't count, and a run there counts only earlier steps'.
        let (own, inner) = all.split_at(tokens.len());
        self.later_uses(own, inner);
        let earlier = self.built_images.clone();
        let earlier_tags = self.tags.clone();
        let mut order = Order::new(errexit && self.conditional == 0);
        let listed = commands(own);
        let last = listed
            .iter()
            .rposition(|(_, words, _)| !words.is_empty())
            .unwrap_or_default();
        // A tag in `$( )` or `sh -c` may run before any of the script's own runs.
        for (_, words, _) in commands(inner) {
            if let Some((src, dst)) = tags::tag_in(&words) {
                self.tags.record(&src, &dst, false, &mut BTreeSet::new());
            }
        }
        let mut own_tags = Tags::default();
        // Tags a build that surely ran gave in words cigen can't see the value of, each with the
        // index of its command (#933).
        let mut unseen_built: Vec<(String, usize)> = Vec::new();
        let all_words: Vec<Vec<&str>> = listed.iter().map(|(_, words, _)| words.clone()).collect();
        let hidden_sets = super::command_values::may_set_variables(own, &self.step_text);
        // Tags the build just before `&&` gave in such words: the next command alone may use them.
        let mut unseen_next: Vec<String> = Vec::new();
        for (index, (before, words, after)) in listed.into_iter().enumerate() {
            let place = order.place(before, &words);
            let unseen_just_built = std::mem::take(&mut unseen_next);
            let next_only = std::mem::take(&mut order.next_only);
            let next_tags = std::mem::take(&mut order.next_tags);
            let counted =
                place.and_then(|_| order.counts(after, index == last, self.conditional == 0));
            if let Some(Build::Context { tags, .. }) = build_in(&words) {
                let unseen =
                    (tags.iter()).filter(|tag| !is_literal(tag) && variables(tag).is_some());
                match counted {
                    Some(Counts::Job) if !hidden_sets => {
                        unseen_built.extend(unseen.map(|tag| (tag.clone(), index)));
                    }
                    Some(Counts::Next) if !hidden_sets => unseen_next.extend(unseen.cloned()),
                    _ => {}
                }
                let built =
                    (tags.iter().filter(|tag| is_literal(tag))).filter_map(|tag| same_image(tag));
                match counted {
                    Some(Counts::Job) => {
                        for image in built {
                            self.tags.sure.remove(&image);
                            self.built_images.insert(image);
                        }
                    }
                    Some(Counts::Next) => order.next_only.extend(built),
                    None => {}
                }
            }
            if let Some((src, dst)) = tags::tag_in(&words) {
                match counted {
                    Some(Counts::Job) => self.tags.record(&src, &dst, true, &mut self.built_images),
                    Some(Counts::Next) => {
                        order
                            .next_tags
                            .record(&src, &dst, true, &mut BTreeSet::new())
                    }
                    None => self.tags.record(&src, &dst, false, &mut BTreeSet::new()),
                }
                own_tags.record(&src, &dst, true, &mut BTreeSet::new());
            }
            if let Some(found) = image_in(&words) {
                let built =
                    |image: &str| self.built_images.contains(image) || next_only.contains(image);
                // The run stands at the top level too, in the build's own shell: in `( )` or a
                // pipeline stage another value may stand for the variable (#935 review).
                // Straight after the build's `&&`, it needs only the build's own shell.
                let in_shell = order.depth == 0 && order.case == 0 && !order.lost;
                let after_build = before == Some("&&") && in_shell && !unseen_just_built.is_empty();
                let run_on_top =
                    (place.is_some() || after_build) && !matches!(after, Some("|" | "|&"));
                let local = |reference: &str| {
                    run_on_top
                        && (unseen_just_built.iter().any(|tag| tag == reference)
                            || unseen_built.iter().any(|(tag, at)| {
                                tag == reference
                                    && unseen_tag_holds(reference, &all_words[at + 1..index])
                            }))
                };
                let found = match found {
                    RunImage::Reference(reference) if local(&reference) => Vec::new(),
                    RunImage::Reference(reference) => {
                        let mut tags = self.tags.clone();
                        tags.sure.extend(next_tags.sure.clone());
                        tags.resolve(&reference, &built)
                    }
                    found => vec![found],
                };
                for found in found {
                    self.run_image(found);
                }
            }
        }
        // A run in `$( )` or `sh -c` may come before any of the script's own tags.
        let mut inner_tags = earlier_tags;
        for (key, srcs) in own_tags.all_maybe().maybe {
            inner_tags.maybe.entry(key).or_default().extend(srcs);
        }
        for (_, words, _) in commands(inner) {
            if let Some((src, dst)) = tags::tag_in(&words) {
                inner_tags.record(&src, &dst, false, &mut BTreeSet::new());
            }
            match image_in(&words) {
                Some(RunImage::Reference(reference)) => {
                    let built = |image: &str| earlier.contains(image);
                    for found in inner_tags.resolve(&reference, &built) {
                        self.run_image(found);
                    }
                }
                Some(found) => self.run_image(found),
                None => {}
            }
        }
    }

    pub(super) fn run_image(&mut self, found: RunImage) {
        match found {
            RunImage::Reference(reference) if is_literal(&reference) => {
                self.images
                    .insert(super::command_values::unmarked(&reference));
            }
            RunImage::Reference(reference) => {
                self.unplaced.insert(format!(
                    "`{}`, an image a container runs from by a reference cigen can't see",
                    reference.replace(UNREADABLE, "…")
                ));
            }
            RunImage::Unreadable(why) => {
                self.unplaced.insert(why);
            }
        }
    }
}

/// The names of the variables `reference` expands, when it's made only of literal text and
/// plain `$NAME` or `${NAME}` expansions: None for anything else (`$(…)`, `${NAME:-x}`, a word
/// cigen can't read).
fn variables(reference: &str) -> Option<BTreeSet<String>> {
    if reference.contains([
        UNREADABLE,
        super::command_values::MARK,
        '`',
        '*',
        '?',
        '[',
        ' ',
    ]) {
        return None;
    }
    let name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut names = BTreeSet::new();
    let mut rest = reference;
    while let Some(at) = rest.find('$') {
        let after = &rest[at + 1..];
        let (found, next) = match after.strip_prefix('{') {
            Some(inner) => {
                let end = inner.find('}')?;
                (&inner[..end], &inner[end + 1..])
            }
            None => {
                let end = after.find(|c: char| !name(c)).unwrap_or(after.len());
                (&after[..end], &after[end..])
            }
        };
        let valid = found
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && found.chars().all(name);
        if !valid {
            return None;
        }
        names.insert(found.to_string());
        rest = next;
    }
    Some(names)
}

/// Whether the variables of `reference` (a tag a build gave) hold the same values through
/// `between`, the commands from the build to the run: none of them assigns one (`H=x`), or
/// names one as an argument of a builtin that sets variables (`read H`, `export H=x`): any word
/// that names one other than as an expansion counts as setting it.
pub(super) fn unseen_tag_holds(reference: &str, between: &[Vec<&str>]) -> bool {
    let Some(names) = variables(reference) else {
        return false;
    };
    between.iter().flatten().all(|word| {
        names.iter().all(|name| {
            let mut rest = *word;
            while let Some(at) = rest.find(name.as_str()) {
                let before = rest[..at].chars().next_back();
                let after = rest[at + name.len()..].chars().next();
                let part_of_word =
                    |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
                let expanded =
                    rest[..at].ends_with('$') || (rest[..at].ends_with("${") && after == Some('}'));
                if !part_of_word(before) && !part_of_word(after) && !expanded {
                    return false;
                }
                rest = &rest[at + name.len()..];
            }
            true
        })
    })
}

/// Each command in `tokens`, without its redirections, with the separator before and after it
/// (`None` at either end).
pub(super) fn commands(tokens: &[String]) -> Vec<(Option<&str>, Vec<&str>, Option<&str>)> {
    let mut found = Vec::new();
    let mut before = None;
    let mut start = 0;
    for (index, token) in tokens.iter().enumerate() {
        if SEPARATORS.contains(&token.as_str()) {
            let words = without_redirections(&tokens[start..index]);
            found.push((before, words, Some(token.as_str())));
            before = Some(token.as_str());
            start = index + 1;
        }
    }
    found.push((before, without_redirections(&tokens[start..]), None));
    found
}

/// Where a build stands in its script, so that only one that surely ran before what follows it
/// counts: at the top level (in no `if`, `case`, loop, function, group or subshell), first in
/// its list (after `;`, a line or the start), not negated, and either followed by `&&` (which
/// counts for the next command alone) or, with errexit on, ending its list. A script whose
/// shape cigen loses track of counts no build after that.
struct Order {
    errexit: bool,
    depth: usize,
    case: usize,
    lost: bool,
    /// Tags a build just before `&&` made: the next command alone may use them.
    next_only: BTreeSet<String>,
    /// Names a `docker tag` just before `&&` gave: the next command alone may use them.
    next_tags: Tags,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Counts {
    /// For every command after it in the job.
    Job,
    /// For the next command alone.
    Next,
}

const OPENERS: &[&str] = &[
    "if", "while", "until", "for", "select", "{", "function", "[[",
];
const CLOSERS: &[&str] = &["fi", "done", "}"];
const INSIDE: &[&str] = &["then", "do", "else", "elif", "!", "time", "coproc"];

impl Order {
    fn new(errexit: bool) -> Self {
        Self {
            errexit,
            depth: 0,
            case: 0,
            lost: false,
            next_only: BTreeSet::new(),
            next_tags: Tags::default(),
        }
    }

    /// Follows the script's shape through the command `words` after `before`: `Some` when it
    /// stands at the top level, first in its list.
    fn place(&mut self, before: Option<&str>, words: &[&str]) -> Option<()> {
        match before {
            // A `case` pattern's `)` isn't a subshell's.
            Some("(") if self.case == 0 => self.depth += 1,
            Some(")") if self.case == 0 => self.close(),
            _ => {}
        }
        if words.iter().any(|word| word.contains(UNREADABLE)) {
            self.lost = true;
        }
        let mut top =
            !self.lost && self.depth == 0 && self.case == 0 && matches!(before, None | Some(";"));
        let mut rest = words;
        while let [first, tail @ ..] = rest
            && INSIDE.contains(first)
        {
            top = false;
            rest = tail;
        }
        match rest.first().copied() {
            Some(word) if OPENERS.contains(&word) => {
                // `[[ … ]]` is one command: only its own words are inside it.
                if word != "[[" {
                    self.depth += 1;
                }
                top = false;
            }
            Some("case") => {
                self.case += 1;
                top = false;
            }
            Some("esac") => {
                match self.case.checked_sub(1) {
                    Some(case) => self.case = case,
                    None => self.lost = true,
                }
                top = false;
            }
            Some(word) if CLOSERS.contains(&word) => {
                self.close();
                top = false;
            }
            Some("set") => self.set(&rest[1..], top),
            _ => {}
        }
        top.then_some(())
    }

    fn close(&mut self) {
        match self.depth.checked_sub(1) {
            Some(depth) => self.depth = depth,
            None => self.lost = true,
        }
    }

    /// `set -e`, `set +e`, `set -o errexit`, `set +o errexit`: `-e` counts only at the top
    /// level, while `+e` anywhere may have turned errexit off.
    fn set(&mut self, args: &[&str], top: bool) {
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let on = arg.starts_with('-');
            let named = matches!(*arg, "-o" | "+o");
            let errexit = if named {
                args.next() == Some(&"errexit")
            } else {
                (arg.starts_with(['-', '+'])) && !arg.starts_with("--") && arg.contains('e')
            };
            if errexit && !on {
                self.errexit = false;
            } else if errexit && top {
                self.errexit = true;
            }
        }
    }

    /// Whether a build at the top level, followed by `after`, counts: `last` when nothing comes
    /// after it, so the step fails with it.
    fn counts(&self, after: Option<&str>, last: bool, step_runs: bool) -> Option<Counts> {
        if !step_runs {
            return None;
        }
        match after {
            Some("&&") => Some(Counts::Next),
            None | Some(";") if self.errexit || last => Some(Counts::Job),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
