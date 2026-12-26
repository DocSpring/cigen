//! The files one string of a step names, from where its step may be.

use super::parameters::Filled;
use super::step_patterns;
use super::{BACKSLASH, BASH_WITHOUT_ERREXIT, MAX_CDS, Starts, Walk};
use crate::inputs::paths::{
    Move, Place, Shell, cd_moves, lines_joined, literal_words, may_change_directory, normalize,
    shell_tokens, strict_moves_after, templates_restored,
};
use crate::templates;
use std::collections::BTreeSet;
use std::path::Path;

/// Programs that make links, as `cp -s` does: one in a step cigen couldn't read may have left
/// one (#999).
const LINKERS: &[&str] = &["ln", "link"];

/// Programs that copy links (#580, #588): one in a step cigen couldn't read may have left a link
/// when there's one to copy, the checkout's or one the job made (#999).
const COPIERS: &[&str] = &["cp", "mv", "rsync", "ditto"];

/// Words that end a command in [`shell_tokens`]' output, besides its separators.
const ENDS: &[&str] = &["do", "done", "then", "fi", "else", "elif", "esac", "{", "}"];

/// Where each command among `tokens`, a step cigen couldn't read, may leave a link: the literal
/// folder its destination starts with, or `""` for anywhere. With `linkers`, the commands that
/// make links (`ln`, `link`, `cp -s`); without, those that copy them. In a step that changes
/// directory, or for a destination with no literal folder, that's anywhere; one outside the
/// project leaves none in it.
fn unread_places(tokens: &[String], linkers: bool, holds: &dyn Fn(&str) -> bool) -> Vec<String> {
    let moves = (tokens.iter()).any(|token| matches!(token.as_str(), "cd" | "pushd" | "popd"));
    let mut places = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let base = token.rsplit('/').next().unwrap_or(token);
        if !LINKERS.contains(&base) && !COPIERS.contains(&base) {
            continue;
        }
        let args: Vec<&str> = (tokens[at + 1..].iter())
            .map(String::as_str)
            .take_while(|word| {
                !crate::inputs::paths::SEPARATORS.contains(word) && !ENDS.contains(word)
            })
            .collect();
        let symbolic = base == "cp"
            && args.iter().any(|word| {
                *word == "--symbolic-link"
                    || word.strip_prefix('-').is_some_and(|letters| {
                        !letters.starts_with('-')
                            && letters[..letters.find(['t', 'S']).unwrap_or(letters.len())]
                                .contains('s')
                    })
            });
        if (LINKERS.contains(&base) || symbolic) != linkers {
            continue;
        }
        places.extend(match moves {
            true => Some(String::new()),
            false => destination(base, &args, holds),
        });
    }
    places
}

/// Where `base` with `args` puts what it makes: the `-t` folder in any spelling, else the last
/// operand, or for `ln` with one operand that operand's name in the step's directory. `""` for a
/// spelling cigen doesn't read or no destination; None for one outside the project. `holds`
/// says whether a path from the home folder holds the project ([`literal_folder`]).
fn destination(base: &str, args: &[&str], holds: &dyn Fn(&str) -> bool) -> Option<String> {
    let mut folder = None;
    let mut operands = Vec::new();
    let mut words = args.iter().copied();
    let mut options_end = false;
    while let Some(word) = words.next() {
        if options_end || !word.starts_with('-') || word == "-" {
            operands.push(word);
        } else if word == "--" {
            options_end = true;
        } else if let Some(dir) = word.strip_prefix("--target-directory=") {
            folder = Some(dir);
        } else if word == "--target-directory" {
            folder = Some(words.next().unwrap_or_default());
        } else if word == "--suffix" {
            words.next();
        } else if word.starts_with("--") {
        } else if base != "rsync" && base != "ditto" {
            // A cluster: `t` and `S` take the rest of it, or the next word.
            let letters = &word[1..];
            if let Some(at) = letters.find(['t', 'S']) {
                let rest = &letters[at + 1..];
                let value = if rest.is_empty() {
                    words.next().unwrap_or_default()
                } else {
                    rest
                };
                if letters[at..].starts_with('t') {
                    folder = Some(value);
                }
            }
        }
    }
    let target = match (folder, operands.as_slice()) {
        (Some(folder), _) => folder.to_string(),
        // `ln x` links `x`'s name here; one that expands is anywhere (`literal_folder`).
        (None, [only]) if LINKERS.contains(&base) => {
            (only.trim_end_matches('/').rsplit('/').next())
                .unwrap_or_default()
                .to_string()
        }
        (None, [.., last]) => (*last).to_string(),
        (None, []) => return Some(String::new()),
    };
    literal_folder(&target, holds)
}

/// The literal folder `word` starts with, up to its last `/` before a quote or anything the
/// shell expands (`plugins/` of `plugins/$(x)/gems`), or `word` itself when it's literal; `""`
/// when there's none, and None for a path outside the project. One that climbs to the root or
/// out of it resolves to anywhere (`through_links::made_by`). A path from the home folder
/// (`~/.local/bin`, `"$HOME/.local/bin/"`) is outside only when all of it is literal, with no
/// `..`, and it doesn't hold the project (`holds`, given the path after the home folder): the
/// home folder itself, or a folder on the way to the checkout, is anywhere.
fn literal_folder(word: &str, holds: &dyn Fn(&str) -> bool) -> Option<String> {
    if let Some(rest) = from_home(word) {
        let literal = !rest.contains(['$', '`', '*', '?', '[', '{', '\\', '\'', '"'])
            && !rest.split('/').any(|part| part == "..");
        return match literal && !holds(&rest) {
            true => None,
            false => Some(String::new()),
        };
    }
    let word = match word.strip_prefix(crate::inputs::paths::ROOT) {
        Some(rest) => rest.trim_start_matches('/'),
        None if word.starts_with('/') => return None,
        // Another user's home (`~circleci/project` is CircleCI's project) or `~+` may hold the
        // project (#1044).
        None if word.starts_with('~') => return Some(String::new()),
        None => word,
    };
    let place = match word.find(['$', '`', '*', '?', '[', '{', '\\', '"', '\'']) {
        Some(at) => word[..at].rsplit_once('/').map_or("", |(folder, _)| folder),
        None => word.trim_end_matches('/'),
    };
    Some(place.to_string())
}

/// [`Walk::home_holds_project`], for a job with `rules` whose runner cigen places (`placed`).
fn home_holds_project(rules: &crate::inputs::paths::Rules, placed: bool, rest: &str) -> bool {
    if !placed {
        return true;
    }
    if rules.circleci() {
        let path = format!("~/{rest}");
        return rules.holds_working_directory(&path) || rules.in_working_directory(&path);
    }
    matches!(rest.split('/').next(), None | Some("" | "work"))
}

/// The path after the home folder when `word` starts with it (`~`, `$HOME` or `${HOME}`, with
/// its double quotes taken out, which change nothing here): `""` for the home folder itself.
fn from_home(word: &str) -> Option<String> {
    let word = word.replace('"', "");
    for home in ["~", "$HOME", "${HOME}"] {
        if let Some(rest) = word.strip_prefix(home) {
            if rest.is_empty() {
                return Some(String::new());
            }
            if let Some(rest) = rest.strip_prefix('/') {
                return Some(rest.trim_start_matches('/').to_string());
            }
        }
    }
    None
}

mod comments;
mod named;
mod sourced;

impl Walk<'_> {
    /// Whether `rest`, a path after the home folder, may hold the project: CircleCI's
    /// `working_directory` or a folder on the way to it, and on a GitHub-hosted runner the home
    /// folder itself or `work`, which holds the workspace. Where cigen can't place the runner
    /// (self-hosted, an orb's executor, macOS or Windows), the workspace may be anywhere under
    /// home (`~/actions-runner/_work/r/r`), so every home path may hold it (#1036's placement).
    fn home_holds_project(&self, rest: &str) -> bool {
        home_holds_project(&self.rules, self.case_sensitive, rest)
    }

    /// The files `text` names, from where the script may be when it names them. A `script`
    /// (a step's `run` or `command`) is placed only if the strict grammar reads all of it; the
    /// raw-text check can only refuse it more (a script the grammar reads as not moving, whose
    /// text may move, is refused too). Any other text is data the walker reads for paths.
    pub(super) fn text(&mut self, text: &str, starts: &Starts, script: bool) {
        // A command's parameter, from its default or a call: read the text once with each value,
        // filled by the provider's own single pass, and count what any names.
        let rules = if self.rules.circleci() {
            templates::Rules::CircleCi
        } else {
            templates::Rules::GitHub
        };
        match super::parameters::instances(text, &self.parameters, rules) {
            Filled::Texts(texts) => {
                // CircleCI is taken to fill a command's text in one pass, as the GitHub provider
                // does. Nothing proves it doesn't read a tag a value built (`<` before
                // `< parameters.x >>`), so such a text is one cigen can't see.
                let built = (rules == templates::Rules::CircleCi)
                    .then(|| {
                        texts.iter().find_map(|text| {
                            templates::named(text, rules)
                                .first()
                                .map(|tag| tag.to_string())
                        })
                    })
                    .flatten();
                if let Some(tag) = built {
                    self.unplaced.insert(format!(
                        "`<< {tag} >>`, a tag a command's parameter builds, which CircleCI may fill again"
                    ));
                    return;
                }
                for text in texts {
                    self.text_with_matrix(&text, starts, script, true);
                }
            }
            Filled::Untouched | Filled::Unknown => {
                self.text_with_matrix(text, starts, script, false);
            }
        }
    }

    /// The files `text` names, read as it stands. Text whose templates are filled already is
    /// read as written: what is left of `<<` in it is the shell's.
    pub(super) fn read(&mut self, text: &str, starts: &Starts, script: bool, filled: bool) {
        // A script the step sources first that only exports literals is an input, and the step
        // reads as if it didn't source it (#904).
        if script && let Some(rest) = self.without_sourced(text, starts) {
            return self.read(&rest, starts, script, filled);
        }
        self.rules.sql_env = self.sql_env_for(text);
        if script && super::sql_env::names_env_files(text) {
            self.env_written = true;
        }
        let normalized = if filled {
            lines_joined(text)
        } else {
            normalize(text, self.rules.circleci())
        };
        // The globs each `compgen -G` the grammar read lists (`Carried::listed`).
        let listed = std::cell::RefCell::new(Vec::new());
        // The packages a runner fetches unless the project installed them (`Carried::packages`).
        let packages = std::cell::RefCell::new(Vec::new());
        // The write targets that climb above the step's directory (`Carried::climbs`).
        let climbs = std::cell::RefCell::new(Vec::new());
        // Where the step's symbolic links lead (`Carried::links`).
        let links = std::cell::RefCell::new(Vec::new());
        // The links the step makes (`Carried::made`).
        let made = std::cell::RefCell::new(Vec::new());
        // What the step would be refused for after what trusted steps left (`origins`).
        let probed = std::cell::RefCell::new(Vec::new());
        let trusted_left = if script { self.trusted_left() } else { None };
        let read = |shell: Shell| {
            // Under `lastpipe` the last command of a pipeline runs in this shell.
            let subshell_pipes = shell.subshell_pipes && !normalized.contains("lastpipe");
            let tokens: Vec<String> = shell_tokens(text, shell.windows)
                .iter()
                .map(|token| self.rules.rooted(token))
                .collect();
            let moves = if script {
                let mut outside = self.outside_written.borrow_mut();
                if let Some(left) = &trusted_left {
                    probed.borrow_mut().extend(super::probe::refusals(
                        &normalized,
                        shell.windows,
                        &self.rules,
                        &outside,
                        left,
                    ));
                }
                // The write cigen can't name, as the config wrote it (#595).
                let quoted = outside.unnamed_line.is_some();
                // A same-run artifact's archives are trusted only from the root (#579).
                let away =
                    !starts.start.is_empty() || starts.dirs.iter().any(|dir| !dir.is_empty());
                let artifacts = if away {
                    std::mem::take(&mut outside.artifacts)
                } else {
                    Vec::new()
                };
                let moves =
                    strict_moves_after(&normalized, shell.windows, &self.rules, &mut outside)
                        .into_iter()
                        .map(|step| match step {
                            Move::Unreadable(why) => {
                                Move::Unreadable(templates_restored(text, &why))
                            }
                            step => step,
                        })
                        .collect::<Vec<_>>();
                if !quoted && let Some(line) = &outside.unnamed_line {
                    outside.unnamed_line = Some(templates_restored(text, line));
                }
                if away {
                    outside.artifacts = artifacts;
                }
                listed.borrow_mut().append(&mut outside.listed);
                packages.borrow_mut().append(&mut outside.packages);
                climbs.borrow_mut().append(&mut outside.climbs);
                links.borrow_mut().append(&mut outside.links);
                made.borrow_mut().append(&mut outside.made);
                let reads_a_move = moves
                    .iter()
                    .any(|step| step.changes_directory() || matches!(step, Move::Unreadable(_)));
                match may_change_directory(&normalized, subshell_pipes) {
                    Some(why) if !reads_a_move => vec![Move::Unreadable(format!(
                        "{why}, which the grammar reads as no change of directory"
                    ))],
                    _ => moves,
                }
            } else {
                cd_moves(&tokens, shell.windows)
            };
            (tokens, moves)
        };
        let (mut tokens, moves) = read(starts.shell.unwrap_or(BASH_WITHOUT_ERREXIT));
        // The words a literal set earlier was put into (#802), each a command of its own, so a
        // file the grammar reads the step naming is named here too.
        if script && !starts.shell.is_some_and(|shell| shell.windows) {
            for word in literal_words(&normalized) {
                tokens.push(";".to_string());
                tokens.push(self.rules.rooted(&word));
            }
        }
        // The other reading's must match moves for moves, so this one's climbs are its too.
        let mut climbs = climbs.take();
        if starts.shell.is_none() && text.contains('\\') {
            // A runner that may be Windows: the script must move the same either way.
            let (windows_tokens, windows_moves) = read(Shell {
                windows: true,
                errexit: false,
                subshell_pipes: false,
            });
            if windows_moves != moves {
                self.unplaced.insert(BACKSLASH.to_string());
                return;
            }
            // Each reading's commands stay apart (`docker_builds`).
            tokens.push(";".to_string());
            tokens.extend(windows_tokens);
        }
        for why in probed.take() {
            self.needed_trusted(&templates_restored(text, &why));
        }
        // A trusted or set-aside step's refusal is a note (`trusted`), its words' globs patterns.
        let (moves, unread) = match script {
            true => self.lenient_moves(moves),
            false => (moves, false),
        };
        let mut unread_globs = BTreeSet::new();
        // Where the links may land that a step cigen couldn't read makes or copies (#999).
        let (unread_links, unread_copies) = match unread {
            true => {
                let holds = |rest: &str| self.home_holds_project(rest);
                (
                    unread_places(&tokens, true, &holds),
                    unread_places(&tokens, false, &holds),
                )
            }
            false => (Vec::new(), Vec::new()),
        };
        if unread {
            unread_globs = super::trusted::globs(&tokens);
            // `$PWD/tools/m.sh`: from where the step runs, which it never left.
            let from_here = super::trusted::from_working_directory(&tokens);
            tokens.extend(from_here);
        }
        let changes = moves.iter().filter(|step| step.changes_directory()).count();
        if changes > MAX_CDS {
            self.unplaced.insert(format!(
                "{changes} directory changes in one step (cigen follows up to {MAX_CDS})"
            ));
            return;
        }
        let targets: Vec<&String> = moves
            .iter()
            .filter_map(|step| match step {
                Move::Cd(target) | Move::Push(target) => Some(target),
                _ => None,
            })
            .collect();
        let errexit = starts.shell.is_some_and(|shell| shell.errexit);
        let before = self.unplaced.clone();
        if let Some(dir) = &starts.outside {
            self.downloads_outside(&climbs, &format!("in the `working-directory` {dir}"));
        }
        let followed = self.follow(&moves, &starts.start, errexit, &mut climbs);
        self.name_lines(&before, text);
        // A climb `follow` didn't reach a command for, from anywhere the step may be.
        let mut reached: BTreeSet<String> = followed.iter().cloned().collect();
        reached.insert(starts.start.clone());
        let mut out = None;
        'placed: for (_, placed) in &climbs {
            for dir in &reached {
                out = self.placed_out(dir, placed);
                if out.is_some() {
                    break 'placed;
                }
            }
        }
        if let Some(why) = out {
            self.unplaced.insert(why);
            return;
        }
        // Every directory the script might be in: those the first pass reached, existing or
        // not, then each `cd` from any of them, existing ones only.
        let mut dirs = starts.dirs.clone();
        dirs.insert(starts.start.clone());
        dirs.extend(followed.iter().cloned());
        // Where the script may be, which `.` names: where it starts and where its moves reach.
        // `dirs` also holds where an earlier default could have started it (the root, under a
        // step's own `working-directory`), which a word's files are looked up from as well. An
        // unread step's moves are never followed, so its `.` is narrowed only when it can't move.
        let mut here: BTreeSet<String> = followed.into_iter().collect();
        here.insert(starts.start.clone());
        let Some(root) = self.root else {
            if script {
                self.docker_builds(&tokens, &dirs);
                self.docker_mounts(&tokens, &dirs);
                self.docker_runs(&tokens, errexit);
                self.docker_composes(&tokens, &dirs);
            }
            return;
        };
        // A copy carries a link only when there's one to copy: the checkout's, or the job's.
        let links_to_copy = !unread_copies.is_empty()
            && (!self.outside_written.borrow().made_links.is_empty()
                || crate::tree::links_under(root, Path::new(""))
                    .map_or(true, |found| !found.is_empty()));
        let copied = if links_to_copy {
            unread_copies
        } else {
            Vec::new()
        };
        (made.borrow_mut()).extend(
            (unread_links.into_iter().chain(copied)).map(crate::inputs::paths::Made::Unread),
        );
        if let Some(why) =
            self.through_a_link(root, &dirs, &made.borrow(), &links.borrow(), &targets, text)
        {
            self.unplaced.insert(why);
            return;
        }
        for target in targets {
            let mut reached = Vec::new();
            for from in &dirs {
                if let Place::Inside(dir) = self.rules.directory(from, target)
                    && !dirs.contains(&dir)
                {
                    match crate::tree::is_dir(root, Path::new(&dir)) {
                        Ok(true) => reached.push(dir),
                        Ok(false) => {}
                        Err(error) => {
                            self.unplaced.insert(format!("`{dir}`: {error}"));
                            return;
                        }
                    }
                }
            }
            here.extend(reached.iter().cloned());
            dirs.extend(reached);
        }
        if script {
            // A tool a script runs after a `cd` reads that directory's pins (`dir_pins`).
            self.dirs.extend(dirs.iter().cloned());
            self.docker_builds(&tokens, &dirs);
            self.docker_mounts(&tokens, &dirs);
            self.docker_runs(&tokens, errexit);
            self.docker_composes(&tokens, &dirs);
            self.hook_runners(&tokens, &dirs);
        }
        if let Some(why) = self.node_packages(root, &starts.start, &here, &dirs, &packages.borrow())
        {
            self.unplaced.insert(why);
        }
        // A glob `compgen -G` matches: whether a tracked file matches it decides the step.
        // A trusted step's own globs count the same way.
        let listed = listed.borrow();
        let globs = (listed.iter().map(|glob| (glob, step_patterns::LISTED))).chain(
            unread_globs
                .iter()
                .map(|glob| (glob, step_patterns::UNREAD_GLOB)),
        );
        for (glob, reason) in globs {
            for dir in &dirs {
                let glob = glob.trim_start_matches("./");
                let pattern = match dir.as_str() {
                    "" => glob.to_string(),
                    dir => format!("{dir}/{glob}"),
                };
                self.add_pattern(pattern, reason);
            }
        }
        // A step whose text may move its shell (`cd ..`, an `eval`) may run its refused command
        // anywhere it went, which `lenient_moves` stopped following: `.` is every directory then.
        let here = match super::trusted::may_move(text) {
            true => &dirs,
            false => &here,
        };
        // A script it sources may change what every later word means (#903): the whole
        // project counts, unless cigen read each and took it out first (#904). A comment's or a
        // sentence's `.` (`(first line only).`) sources nothing.
        let read = comments::sentence_periods(&comments::strip(text)).into_owned();
        if unread && super::trusted::sources(&read) {
            self.add_pattern("**".to_string(), step_patterns::SOURCES);
        }
        self.named_files(root, text, &tokens, unread.then_some(here), &dirs, script);
    }
}

#[cfg(test)]
mod unread_tests {
    use super::{destination, home_holds_project, literal_folder};
    use crate::inputs::paths::Rules;

    #[test]
    fn a_home_folder_holds_the_project_where_the_runner_puts_it() {
        let circleci = Rules::new(Some("~/project"));
        let other = Rules::new(Some("~/code/app"));
        let github = Rules::new(None);
        for (rules, placed, rest, holds) in [
            (&github, false, ".local/bin", true),
            (&circleci, false, ".local/bin", true),
            (&circleci, true, ".local/bin", false),
            (&circleci, true, "", true),
            (&circleci, true, "project", true),
            (&circleci, true, "project/x", true),
            (&circleci, true, "work", false),
            (&other, true, "code", true),
            (&other, true, "project", false),
            (&github, true, ".local/bin", false),
            (&github, true, "", true),
            (&github, true, "work", true),
            (&github, true, "work/r/r", true),
            (&github, true, "project", false),
        ] {
            assert_eq!(
                home_holds_project(rules, placed, rest),
                holds,
                "{placed} {rest}"
            );
        }
    }

    fn literal_folder_(word: &str) -> Option<String> {
        literal_folder(word, &|rest| rest.is_empty())
    }

    #[test]
    fn a_folder_from_home_is_outside_when_literal() {
        for word in [
            "~/.local/bin",
            "\"$HOME/.local/bin/\"",
            "${HOME}/.cargo/bin",
            "\"$HOME\"/.local/bin",
        ] {
            assert_eq!(literal_folder_(word), None, "{word}");
        }
        for word in [
            "~",
            "~/",
            "\"$HOME\"",
            "$HOME/$X",
            "$HOME/.local/../x",
            "\"$HOME/.local/$X\"/..",
            "'$HOME'/x",
            "~circleci/project/x",
            "~runner/work",
            "~+/x",
        ] {
            assert_eq!(literal_folder_(word).as_deref(), Some(""), "{word}");
        }
    }

    #[test]
    fn a_literal_folder_stops_at_a_quote_or_an_expansion() {
        assert_eq!(
            literal_folder_("plugins/$(x)/gems").as_deref(),
            Some("plugins")
        );
        assert_eq!(
            literal_folder_("plugins/\"$X\"").as_deref(),
            Some("plugins")
        );
        assert_eq!(literal_folder_("plugins/'x'").as_deref(), Some("plugins"));
        assert_eq!(literal_folder_("\"$X\"/a").as_deref(), Some(""));
        assert_eq!(
            literal_folder_("plugins/gems/").as_deref(),
            Some("plugins/gems")
        );
        assert_eq!(literal_folder_("/opt/x"), None);
    }

    #[test]
    fn a_destination_reads_each_folder_spelling() {
        let of = |base: &str, line: &str| {
            destination(base, &line.split(' ').collect::<Vec<_>>(), &|_| false)
        };
        assert_eq!(
            of("cp", "--target-directory=plugins tools/sub $X").as_deref(),
            Some("plugins")
        );
        assert_eq!(
            of("cp", "--target-directory plugins tools/sub").as_deref(),
            Some("plugins")
        );
        assert_eq!(
            of("cp", "-tplugins tools/sub $X").as_deref(),
            Some("plugins")
        );
        assert_eq!(
            of("cp", "-at plugins tools/sub $X").as_deref(),
            Some("plugins")
        );
        assert_eq!(of("ln", "-st plugins $D").as_deref(), Some("plugins"));
        assert_eq!(of("cp", "-S .orig a plugins").as_deref(), Some("plugins"));
        assert_eq!(of("ln", "-s /opt/tool/bin").as_deref(), Some("bin"));
        assert_eq!(of("ln", "-s $D").as_deref(), Some(""));
        assert_eq!(of("rsync", "-at a dist/").as_deref(), Some("dist"));
        assert_eq!(of("cp", "-a").as_deref(), Some(""));
    }
}
