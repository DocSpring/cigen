//! The globals `.star` files see: Starlark's standard library with `json` and `print`, and
//! `cigen` (registering config), `repo` (the project's tracked files) and `yaml`.

use crate::convert;
use crate::loader::Loader;
use crate::protocol::{Out, Registration};
use starlark::any::ProvidesStaticType;
use starlark::collections::SmallMap;
use starlark::environment::{GlobalsBuilder, LibraryExtension};
use starlark::eval::Evaluator;
use starlark::values::Value;
use starlark::values::none::NoneType;
use std::cell::RefCell;

/// What one entry file registers, in call order.
#[derive(Debug, Default)]
pub struct Registrations(RefCell<Vec<Registration>>);

/// What a native function needs from the evaluation it's called in (the evaluator's `extra`).
#[derive(ProvidesStaticType)]
pub struct Context<'a> {
    pub loader: &'a Loader,
    /// Only an entry's evaluation has one: a loaded helper's top level runs once, for
    /// whichever entry loads it first, so a registration there would depend on the order
    /// entries run in.
    pub registrations: Option<&'a Registrations>,
}

fn context<'a>(eval: &Evaluator<'_, 'a, '_>) -> anyhow::Result<&'a Context<'a>> {
    eval.extra
        .and_then(|extra| extra.downcast_ref::<Context>())
        .ok_or_else(|| anyhow::anyhow!("cigen's builtins run only while cigen loads a config"))
}

impl Registrations {
    pub fn take(&self) -> Vec<Registration> {
        self.0.take()
    }
}

/// `print` writes to stderr, never into anything cigen generates.
pub struct Stderr;
pub static STDERR: Stderr = Stderr;

impl starlark::PrintHandler for Stderr {
    fn println(&self, text: &str) -> starlark::Result<()> {
        eprintln!("{text}");
        Ok(())
    }
}

pub fn globals() -> starlark::environment::Globals {
    let mut builder =
        GlobalsBuilder::extended_by(&[LibraryExtension::Json, LibraryExtension::Print]);
    builder.namespace("cigen", cigen_functions);
    builder.namespace("repo", repo_functions);
    builder.namespace("yaml", yaml_functions);
    builder.build()
}

fn register<'v>(
    eval: &mut Evaluator<'v, '_, '_>,
    what: &str,
    path: Vec<String>,
    fields: SmallMap<String, Value<'v>>,
) -> anyhow::Result<NoneType> {
    let Some(registrations) = context(eval)?.registrations else {
        anyhow::bail!(
            "`cigen.{what}` ran at the top level of a loaded file. A loaded file runs once, \
             whichever entry loads it first, so it can't register config: define a function \
             there and call it from a top-level `.cigen/*.star` file"
        );
    };
    let value = convert::fields(fields, &path)?;
    let location = eval.call_stack_top_location();
    let (file, line) = match location {
        Some(span) => (
            span.filename().to_string(),
            Some(span.resolve_span().begin.line + 1),
        ),
        None => (String::new(), None),
    };
    registrations.0.borrow_mut().push(Registration {
        path,
        value,
        file,
        line,
    });
    Ok(NoneType)
}

fn name(what: &str, value: &str) -> anyhow::Result<String> {
    if value.is_empty() {
        anyhow::bail!("{what} can't be empty");
    }
    Ok(value.to_string())
}

#[starlark::starlark_module]
fn cigen_functions(builder: &mut GlobalsBuilder) {
    /// A job: `workflows.<workflow>.jobs.<id>`, with the keys a job file has.
    fn job<'v>(
        #[starlark(require = pos)] workflow: &str,
        #[starlark(require = pos)] id: &str,
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> anyhow::Result<NoneType> {
        let path = vec![
            "workflows".to_string(),
            name("a workflow name", workflow)?,
            "jobs".to_string(),
            name("a job id", id)?,
        ];
        register(eval, "job", path, fields)
    }

    /// A command: `commands.<name>`.
    fn command<'v>(
        #[starlark(require = pos)] name: &str,
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> anyhow::Result<NoneType> {
        let path = vec!["commands".to_string(), self::name("a command name", name)?];
        register(eval, "command", path, fields)
    }

    /// A job template: `templates.<name>`.
    fn template<'v>(
        #[starlark(require = pos)] name: &str,
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> anyhow::Result<NoneType> {
        let path = vec![
            "templates".to_string(),
            self::name("a template name", name)?,
        ];
        register(eval, "template", path, fields)
    }

    /// A service container: `services.<name>`, which a job names in its `services`. Its image
    /// can come from a file the project reads (`repo.read(".db-version")`).
    fn service<'v>(
        #[starlark(require = pos)] name: &str,
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> anyhow::Result<NoneType> {
        let path = vec!["services".to_string(), self::name("a service name", name)?];
        register(eval, "service", path, fields)
    }

    /// Workflow-level keys of `workflows.<name>`: its jobs come from `cigen.job`.
    fn workflow<'v>(
        #[starlark(require = pos)] name: &str,
        #[starlark(kwargs)] fields: SmallMap<String, Value<'v>>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> anyhow::Result<NoneType> {
        if fields.contains_key("jobs") {
            anyhow::bail!("`cigen.workflow` takes no `jobs`: register each with `cigen.job`");
        }
        let path = vec![
            "workflows".to_string(),
            self::name("a workflow name", name)?,
        ];
        register(eval, "workflow", path, fields)
    }
}

#[starlark::starlark_module]
fn repo_functions(builder: &mut GlobalsBuilder) {
    /// The text of a file git tracks, by its path from the project.
    fn read(#[starlark(require = pos)] path: &str, eval: &mut Evaluator) -> anyhow::Result<String> {
        host(eval)?.ask(&Out::RepoRead { path })
    }

    /// Whether git tracks a file at `path`.
    fn exists(#[starlark(require = pos)] path: &str, eval: &mut Evaluator) -> anyhow::Result<bool> {
        host(eval)?.ask(&Out::RepoExists { path })
    }

    /// The tracked files `pattern` matches (the syntax `inputs` uses), sorted.
    fn glob(
        #[starlark(require = pos)] pattern: &str,
        eval: &mut Evaluator,
    ) -> anyhow::Result<Vec<String>> {
        host(eval)?.ask(&Out::RepoGlob { pattern })
    }
}

#[starlark::starlark_module]
fn yaml_functions(builder: &mut GlobalsBuilder) {
    /// A YAML document's value, read by cigen the way it reads a `.yml` config file.
    fn decode<'v>(
        #[starlark(require = pos)] text: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> anyhow::Result<Value<'v>> {
        let value: serde_json::Value = host(eval)?.ask(&Out::YamlDecode { text })?;
        Ok(eval.heap().alloc(value))
    }
}

/// cigen, which answers `repo.*` and `yaml.decode`.
fn host<'a>(eval: &Evaluator<'_, 'a, '_>) -> anyhow::Result<&'a crate::host::Host> {
    Ok(context(eval)?.loader.host())
}
