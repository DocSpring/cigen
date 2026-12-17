//! Docker builds a job's steps run (#546): `docker build`, `docker buildx build`,
//! `docker image build` and `docker builder build` (or `podman`) in a script, and the
//! `docker/build-push-action` action. A build reads every file of its context and its
//! Dockerfile, so the job's inputs hash them all: a context of `.` is the whole project.
//!
//! The `.dockerignore` BuildKit reads narrows a context, where cigen reads it (`dockerignore.rs`,
//! #894); otherwise every file under the context counts, so a change to one the build ignores
//! still reruns the job. A build cigen can't read makes the job unhashable, so it
//! always runs: a context or Dockerfile it can't see (a variable, a URL, a path out of the
//! project), `docker buildx bake` (its contexts are in files cigen doesn't read), a named context
//! that isn't a project folder (one that is: `named_contexts.rs`), and options it can't tell
//! apart from the context. A compose build's contexts
//! are read with its compose file (`compose.rs`).

use super::Walk;
use crate::inputs::paths::{UNREADABLE, resolve_dir_each, resolve_each};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::Path;

mod builder;
mod command_values;
mod compose;
pub(in crate::inputs::steps) mod dockerfile;
mod dockerignore;
mod globals;
mod later_use;
mod mounts;
mod moving;
mod named_contexts;
mod parse;
mod routes;
mod runs;
mod substitutions;
mod tags;
pub(in crate::inputs) use builder::JobBuilder;
pub(super) use compose::ComposeEnv;
pub(in crate::inputs) use moving::{build_arg_at, moving};
pub(super) use parse::{Build, builds};
pub(in crate::inputs) use runs::run_image_at;
pub(super) use tags::Tags;

impl Walk<'_> {
    /// The context and Dockerfile of each Docker build in a script's shell words, from each
    /// directory in `dirs` the script may be in when it runs it.
    pub(super) fn docker_builds(&mut self, tokens: &[String], dirs: &BTreeSet<String>) {
        let tokens = self.with_substitutions(tokens);
        // The script's own tags are read after its builds (`docker_runs`): each counts here as
        // one that may have run before the build.
        self.step_tags = Tags::default();
        for (_, words, _) in runs::commands(&tokens) {
            if let Some((src, dst)) = tags::tag_in(&words) {
                self.step_tags
                    .record(&src, &dst, false, &mut BTreeSet::new());
            }
        }
        for build in builds(&tokens) {
            match build {
                Build::Unreadable(why) => {
                    self.unplaced.insert(why);
                }
                Build::Context {
                    context,
                    file,
                    mut build_args,
                    buildkit,
                    ..
                } => {
                    let buildkit = self.builder.certain(buildkit, &self.step_text);
                    // A value made of the job's command inputs is one the hash fills in (#806).
                    let hold = self.command_values_hold(&tokens);
                    for value in build_args.args.values_mut().flatten().filter(|_| hold) {
                        if let Some(marked) = self.marked(value) {
                            *value = marked;
                        }
                    }
                    self.docker_context(
                        &context,
                        file.as_deref(),
                        &build_args,
                        buildkit,
                        dirs,
                        dirs,
                    )
                }
            }
        }
        self.step_tags = Tags::default();
    }

    /// `uses: docker/build-push-action`: its `context` and `file`, from the workspace (an action
    /// doesn't run in a step's `working-directory`). With no `context` it builds the commit's
    /// whole tree (its Git context), as `.` does.
    pub(super) fn docker_action(&mut self, step: &Map<String, Value>) {
        self.docker_uses(step);
        let Some(Value::String(uses)) = step.get("uses") else {
            return;
        };
        if !crate::action_inputs::is_action(uses, "docker/build-push-action") {
            return;
        }
        let with = match crate::action_inputs::json_inputs(step.get("with")) {
            Ok(with) => with,
            Err(why) => {
                self.unplaced
                    .insert(format!("`docker/build-push-action`: {why}"));
                return;
            }
        };
        let input = |key: &str| with.get(key).copied();
        let context = match input("context") {
            None => ".".to_string(),
            Some(Value::String(text)) => {
                let text = text.trim();
                match text.strip_prefix("{{defaultContext}}") {
                    Some("") => ".".to_string(),
                    Some(rest) => match rest.strip_prefix(':') {
                        Some(sub) => sub.to_string(),
                        None => text.to_string(),
                    },
                    None => text.to_string(),
                }
            }
            Some(other) => other.to_string(),
        };
        let file = match input("file") {
            None => None,
            Some(Value::String(text)) => Some(text.trim().to_string()),
            Some(other) => Some(other.to_string()),
        };
        // A Git context reads `file` inside it, a path context from the workspace: both count.
        // `build-args` and `build-contexts`: one `name=value` a line.
        let mut build_args = dockerfile::BuildArgs::default();
        for key in ["build-args", "build-contexts"] {
            match input(key) {
                None => {}
                Some(Value::String(lines)) => {
                    for line in lines.lines().map(str::trim).filter(|line| !line.is_empty()) {
                        match key {
                            "build-args" => build_args.add_arg(line),
                            _ => build_args.add_context(line),
                        }
                    }
                }
                Some(_) => {
                    build_args.unreadable = Some(format!(
                        "`docker/build-push-action`'s `{key}`, which cigen can't read"
                    ));
                }
            }
        }
        let from_root = BTreeSet::from([String::new()]);
        let mut file_dirs = from_root.clone();
        file_dirs.extend(resolve_dir_each("", &context));
        // The action builds with Buildx: BuildKit.
        self.docker_context(
            &context,
            file.as_deref(),
            &build_args,
            true,
            &from_root,
            &file_dirs,
        );
    }

    /// Every file under `context` and the Dockerfile `file`, each from any of its directories.
    fn docker_context(
        &mut self,
        context: &str,
        file: Option<&str>,
        build_args: &dockerfile::BuildArgs,
        buildkit: bool,
        dirs: &BTreeSet<String>,
        file_dirs: &BTreeSet<String>,
    ) {
        // `-` reads the context (or the Dockerfile) from standard input: what feeds it is the
        // script's own text, or a file it names.
        let mut contexts = Vec::new();
        // A Dockerfile from standard input is the script's own text or a file it pipes in:
        // cigen can't read its `FROM` (#808).
        if file == Some("-") || (context == "-" && file.is_none()) {
            self.unplaced.insert(
                "a Dockerfile from standard input, whose `FROM` image cigen can't read".to_string(),
            );
        }
        if context != "-" {
            if unreadable(context) {
                self.unplaced.insert(format!(
                    "`{context}`, a Docker build context cigen can't read"
                ));
                return;
            }
            contexts = dirs
                .iter()
                .flat_map(|dir| resolve_dir_each(dir, context))
                .collect();
            if contexts.is_empty() {
                self.unplaced.insert(format!(
                    "`{context}`, a Docker build context out of the project"
                ));
                return;
            }
        }
        let mut files = Vec::new();
        if let Some(file) = file.filter(|file| *file != "-") {
            if unreadable(file) {
                self.unplaced
                    .insert(format!("`{file}`, a Dockerfile cigen can't read"));
                return;
            }
            files = file_dirs
                .iter()
                .flat_map(|dir| resolve_each(dir, file))
                .collect();
            if files.is_empty() {
                self.unplaced
                    .insert(format!("`{file}`, a Dockerfile out of the project"));
                return;
            }
        }
        let Some(root) = self.root else {
            return;
        };
        // A context that doesn't exist from one of the directories the step may be in has nothing
        // to hash there; one that exists from none of them is one cigen can't see (a Git context
        // docker reads as a URL, a directory an earlier step made), so the job always runs.
        let mut found = contexts.is_empty();
        // With no `-f`, each context's own `Dockerfile` (or `dockerfile`) is the one built.
        let mut dockerfiles = files.clone();
        let mut listed_files = Vec::new();
        for context in contexts.clone() {
            let listed = crate::tree::is_dir(root, Path::new(&context)).and_then(|is_dir| {
                found |= is_dir;
                if is_dir {
                    crate::tree::files_under(root, Path::new(&context))
                } else {
                    Ok(Vec::new())
                }
            });
            match listed {
                Ok(paths) => {
                    let paths = paths.iter().map(|path| crate::pathspec::slash(path));
                    listed_files.push((context, paths.collect::<Vec<_>>()));
                }
                Err(error) => {
                    self.unplaced.insert(format!("`{context}`: {error}"));
                }
            }
        }
        if !found {
            self.unplaced.insert(format!(
                "`{context}`, a Docker build context that isn't in the project"
            ));
            return;
        }
        if file.is_none() {
            for context in &contexts {
                let named = |name: &str| match context.as_str() {
                    "" | "." => name.to_string(),
                    context => format!("{context}/{name}"),
                };
                let first = ["Dockerfile", "dockerfile"]
                    .into_iter()
                    .map(named)
                    .find(|path| crate::tree::is_file(root, Path::new(path)).unwrap_or(false));
                dockerfiles.extend(first);
            }
        }
        let narrowing = match (&listed_files[..], &dockerfiles[..]) {
            ([(context, _)], [] | [_]) => self.read_ignore(
                root,
                context,
                dockerfiles.first().map(String::as_str),
                buildkit,
            ),
            _ => None,
        };
        for (context, paths) in listed_files {
            for path in paths {
                let inside = match context.as_str() {
                    "" | "." => Some(path.as_str()),
                    context => (path.strip_prefix(context)).and_then(|rest| rest.strip_prefix('/')),
                };
                // Left out only when every reading the build may use leaves it out.
                if let (Some((_, ignores)), Some(inside)) = (&narrowing, inside)
                    && ignores.iter().all(|ignore| ignore.excludes(inside))
                {
                    continue;
                }
                let counted = self.submodule_holding(&path).unwrap_or(path);
                self.files.insert(counted);
            }
        }
        // The build reads its Dockerfile and its `.dockerignore` whatever the file leaves out.
        if let Some((ignore_files, _)) = narrowing {
            for file in dockerfiles.iter().cloned().chain(ignore_files) {
                let counted = self.submodule_holding(&file).unwrap_or(file);
                self.files.insert(counted);
            }
        }
        // A named context that is a project folder is hashed here (#835).
        let mut build_args = build_args.clone();
        build_args.folders_hashed = true;
        for dockerfile in &dockerfiles {
            self.dockerfile_images(root, dockerfile, &build_args);
        }
        for (name, value) in &build_args.contexts {
            if dockerfile::is_folder(value) {
                self.named_context(root, name, value, dirs, &dockerfiles, &build_args);
            }
        }
        // BuildKit reads `<Dockerfile>.dockerignore` beside a Dockerfile in place of the
        // context's `.dockerignore` (one beside the context's own `Dockerfile` is in the context).
        let ignores: Vec<String> = files
            .iter()
            .map(|file| format!("{file}.dockerignore"))
            .collect();
        for file in files.into_iter().chain(ignores) {
            match crate::tree::is_file(root, Path::new(&file)) {
                Ok(true) => {
                    let counted = self.submodule_holding(&file).unwrap_or(file);
                    self.files.insert(counted);
                }
                Ok(false) => {}
                Err(error) => {
                    self.unplaced.insert(format!("`{file}`: {error}"));
                }
            }
        }
    }
    /// How a build of `context` with `dockerfile` narrows the context: the ignore files it reads
    /// (each counted), and the readings a file must all leave out to leave the build. BuildKit
    /// reads the Dockerfile's own (`<Dockerfile>.dockerignore`) in place of the context's
    /// `.dockerignore`; the legacy builder reads only the context's. A build that may run on
    /// either (`buildkit` false) leaves out only what both leave out. None, with the reason in
    /// `docker_contexts`, when nothing narrows it: the whole context counts.
    fn read_ignore(
        &mut self,
        root: &Path,
        context: &str,
        dockerfile: Option<&str>,
        buildkit: bool,
    ) -> Option<(Vec<String>, Vec<dockerignore::Ignore>)> {
        let shown = match context {
            "" | "." => ".",
            context => context,
        };
        let in_context = match context {
            "" | "." => ".dockerignore".to_string(),
            context => format!("{context}/.dockerignore"),
        };
        let own_file = dockerfile.map(|file| format!("{file}.dockerignore"));
        let own = match &own_file {
            Some(file) => self.ignore_at(root, file, shown)?,
            None => None,
        };
        match own {
            Some(own) if buildkit => {
                let own_file = own_file.expect("read from it");
                self.docker_contexts
                    .insert(format!("context `{shown}` narrowed by `{own_file}`"));
                Some((vec![own_file], vec![own]))
            }
            Some(own) => {
                let own_file = own_file.expect("read from it");
                let Some(theirs) = self.ignore_at(root, &in_context, shown)? else {
                    self.docker_contexts.insert(format!(
                        "context `{shown}` hashed whole: only BuildKit reads `{own_file}`, the build may run on the legacy builder, and the context has no `.dockerignore` (use `docker buildx build` or set `DOCKER_BUILDKIT=1`)"
                    ));
                    return None;
                };
                self.docker_contexts.insert(format!(
                    "context `{shown}` narrowed by both `{own_file}` and `{in_context}`: the build may run on BuildKit or the legacy builder, so a file counts unless both leave it out (use `docker buildx build` or set `DOCKER_BUILDKIT=1` to read only the first)"
                ));
                Some((vec![own_file, in_context], vec![own, theirs]))
            }
            None => {
                let theirs = self.ignore_at(root, &in_context, shown)??;
                self.docker_contexts
                    .insert(format!("context `{shown}` narrowed by `{in_context}`"));
                Some((vec![in_context], vec![theirs]))
            }
        }
    }

    /// The ignore file `file`, read: `Some(None)` when there's none, None (with the reason in
    /// `docker_contexts`) when cigen doesn't read it.
    fn ignore_at(
        &mut self,
        root: &Path,
        file: &str,
        shown: &str,
    ) -> Option<Option<dockerignore::Ignore>> {
        match crate::tree::read_to_string(root, Path::new(file)) {
            Ok(None) => Some(None),
            Ok(Some(text)) => match dockerignore::parse(&text) {
                Ok(ignore) => Some(Some(ignore)),
                Err(why) => {
                    self.docker_contexts.insert(format!(
                        "context `{shown}` hashed whole: `{file}` {why}, which cigen doesn't read"
                    ));
                    None
                }
            },
            Err(error) => {
                self.docker_contexts
                    .insert(format!("context `{shown}` hashed whole: `{file}`: {error}"));
                None
            }
        }
    }
}

/// Whether a context or Dockerfile is one cigen can't place: it expands, is a glob, a URL, a Git
/// remote (`git@…`, docker's `github.com/…`, a `#ref` fragment), starts from a home directory, or is where the script stopped being readable.
fn unreadable(word: &str) -> bool {
    word.is_empty()
        || word.starts_with(UNREADABLE)
        || word.starts_with('~')
        || word.starts_with("git@")
        || word.starts_with("github.com/")
        || word.contains("://")
        || word.contains(['$', '`', '*', '?', '[', '{', '#'])
}

#[cfg(test)]
mod tests;

impl Walk<'_> {
    /// The images the Dockerfile at `path` pulls, each looked up as a `docker run`'s is, unless
    /// a build earlier in the job tagged it. A name a `docker tag` gave is followed to its source
    /// (#831), as a run's is.
    pub(super) fn dockerfile_images(
        &mut self,
        root: &Path,
        path: &str,
        build_args: &dockerfile::BuildArgs,
    ) {
        let text = match crate::tree::read_to_string(root, Path::new(path)) {
            Ok(Some(text)) => text,
            Ok(None) => return,
            Err(error) => {
                self.unplaced.insert(format!("`{path}`: {error}"));
                return;
            }
        };
        if let Some(why) = &build_args.unreadable {
            self.unplaced.insert(why.clone());
            return;
        }
        let mut tags = self.tags.clone();
        for (key, srcs) in self.step_tags.maybe.clone() {
            tags.maybe.entry(key).or_default().extend(srcs);
        }
        for found in dockerfile::images(&text, path, build_args) {
            let found = match found {
                runs::RunImage::Reference(reference) => {
                    let built = |image: &str| self.built_images.contains(image);
                    tags.resolve(&reference, &built)
                }
                found => vec![found],
            };
            for found in found {
                self.run_image(found);
            }
        }
    }
}

/// The images the Dockerfile `text` (at `file`) pulls when built with no build arguments, as a
/// local Docker action's is (known problem 44): each `FROM`, `COPY --from` and `RUN
/// --mount=from=` image and the `# syntax=` frontend, or why one can't be read.
pub(crate) fn dockerfile_references(text: &str, file: &str) -> Vec<Result<String, String>> {
    (dockerfile::images(text, file, &dockerfile::BuildArgs::default()).into_iter())
        .map(|found| match found {
            runs::RunImage::Reference(reference) if runs::is_literal(&reference) => Ok(reference),
            runs::RunImage::Reference(reference) => Err(format!(
                "`{file}` pulls `{reference}`, an image cigen can't see"
            )),
            runs::RunImage::Unreadable(why) => Err(why),
        })
        .collect()
}
