//! A list of inputs: a job's `inputs` or an input group. Either a glob, a list of globs and
//! `@group` references, or a mapping `{ include: [...], exclude: [...] }` (#346). A list's files
//! are its includes' files minus its excludes' files; an exclude never re-includes, and it
//! applies to everything its list declares, groups included. Excludes touch only declared
//! globs: files a job derives (steps, modules, lockfiles) stay inputs. An entry may also be a
//! command input (`{ command: ... }`, #242), whose output the job's hash covers.

use schemars::JsonSchema;
use serde::{Serialize, Serializer};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InputList {
    /// Globs and `@group` references.
    pub include: Vec<String>,
    /// Globs whose files are left out of what `include` matches.
    pub exclude: Vec<String>,
    /// The command inputs, in the order written (#242).
    pub commands: Vec<CommandInput>,
}

/// An exclude that applies to a glob, and the list it was written in: `@<group>`, or `inputs`
/// for the job's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excluding {
    pub pattern: String,
    pub from: String,
}

/// A glob an input group stands for, with the excludes that apply to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupGlob {
    pub pattern: String,
    pub excludes: Vec<Excluding>,
}

impl InputList {
    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty() && self.commands.is_empty()
    }
}

impl std::ops::Deref for InputList {
    type Target = [String];

    /// The includes: what code that predates excludes reads (`@group` references, globs).
    fn deref(&self) -> &[String] {
        &self.include
    }
}

impl From<Vec<String>> for InputList {
    fn from(include: Vec<String>) -> Self {
        Self {
            include,
            exclude: Vec::new(),
            commands: Vec::new(),
        }
    }
}

// The forms `inputs` takes, for the JSON schema (deserializing is by hand, below).
/// A glob, a list of globs, `@group` references and command inputs, a mapping of `include`
/// and `exclude`, or one command input.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum InputListForms {
    Glob(String),
    Globs(Vec<InputEntry>),
    IncludeExclude(IncludeExclude),
    Command(CommandInput),
}

/// A glob, an `@group` reference, or a command input.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum InputEntry {
    Glob(String),
    Command(CommandInput),
}

/// `{ include: [...], exclude: [...] }`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct IncludeExclude {
    /// Globs, `@group` references and command inputs, as in the list form.
    include: Vec<InputEntry>,
    /// Globs whose files are left out of what `include` matches. They never remove a file the
    /// job's steps name or a module adds. An exclude is your promise that the job doesn't read
    /// those files at run time.
    #[serde(default)]
    exclude: Option<Vec<String>>,
}

impl JsonSchema for InputList {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "InputList".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        InputListForms::json_schema(generator)
    }
}

/// With no exclude, the list form, as `inputs` was always written: a job's definition is part
/// of its hash, so moving to the mapping form with no exclude changes no hash.
impl Serialize for InputList {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        /// The includes, then the command inputs: what the job's definition hashes.
        #[derive(Serialize)]
        #[serde(untagged)]
        enum Entry<'a> {
            Glob(&'a String),
            Command(&'a CommandInput),
        }
        let entries = || -> Vec<Entry<'_>> {
            self.include
                .iter()
                .map(Entry::Glob)
                .chain(self.commands.iter().map(Entry::Command))
                .collect()
        };
        if self.exclude.is_empty() {
            if self.commands.is_empty() {
                return self.include.serialize(serializer);
            }
            return entries().serialize(serializer);
        }
        #[derive(Serialize)]
        struct Both<'a> {
            include: Vec<Entry<'a>>,
            exclude: &'a [String],
        }
        Both {
            include: entries(),
            exclude: &self.exclude,
        }
        .serialize(serializer)
    }
}

impl<'a> IntoIterator for &'a InputList {
    type Item = &'a String;
    type IntoIter = std::slice::Iter<'a, String>;

    /// The includes, as [`Deref`](std::ops::Deref) gives them.
    fn into_iter(self) -> Self::IntoIter {
        self.include.iter()
    }
}

mod command;
mod parse;

pub use command::CommandInput;
use parse::show;

#[cfg(test)]
mod tests;
