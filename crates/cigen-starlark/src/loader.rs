//! Parsing `.star` files and answering their `load()`s.
//!
//! `load("//lib/x.star", "f")` names a file from the config directory; any other path is from
//! the loading file's directory. A load must stay inside the config directory and name a `.star`
//! file; cigen, which reads it, refuses one through a link. Each file is evaluated once and
//! frozen, and every later load gets the same frozen module. A cycle of loads is an error
//! naming it.

use crate::builtins::{self, Context};
use crate::eval;
use crate::host::Host;
use crate::protocol::Out;
use anyhow::{Result, bail};
use starlark::environment::{FrozenModule, Globals, Module};
use starlark::eval::{Evaluator, FileLoader};
use starlark::syntax::{AstModule, Dialect};
use starlark::values::FrozenHeapName;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

pub struct Loader {
    host: Host,
    globals: Globals,
    modules: RefCell<BTreeMap<String, FrozenModule>>,
    /// The files being loaded, outermost first
    loading: RefCell<Vec<String>>,
    /// The innermost helper whose evaluation failed, and the line, if the error has one. A load
    /// passes a helper's error on at the `load()` line of the file that loaded it, so this is
    /// where it really happened (the tick budget's error has no line at all).
    failed_in: RefCell<Option<(String, Option<usize>)>>,
    /// Where evaluation is (see [`eval::Position`])
    position: Rc<RefCell<eval::Position>>,
}

/// The [`FileLoader`] for one file, which resolves its relative loads.
pub struct At<'a> {
    pub loader: &'a Loader,
    pub file: String,
}

impl FileLoader for At<'_> {
    fn load(&self, spec: &str) -> starlark::Result<FrozenModule> {
        let path = resolve(&self.file, spec).map_err(starlark::Error::new_other)?;
        self.loader.module(&path)
    }
}

impl Loader {
    pub fn new(host: Host) -> Self {
        Self {
            host,
            globals: builtins::globals(),
            modules: RefCell::default(),
            loading: RefCell::default(),
            failed_in: RefCell::default(),
            position: Rc::default(),
        }
    }

    pub fn host(&self) -> &Host {
        &self.host
    }

    pub fn globals(&self) -> &Globals {
        &self.globals
    }

    /// Statements at the top level (`for`, `if`) are allowed, so an entry can loop over shards.
    fn dialect() -> Dialect {
        Dialect {
            enable_top_level_stmt: true,
            enable_f_strings: true,
            enable_keyword_only_arguments: true,
            ..Dialect::Standard
        }
    }

    /// The helper that failed and the line, if the failure came from one (not the entry).
    pub fn failed_in(&self) -> Option<(String, Option<usize>)> {
        self.failed_in.borrow_mut().take()
    }

    /// Where evaluation is, entries and helpers alike.
    pub fn position(&self) -> Rc<RefCell<eval::Position>> {
        Rc::clone(&self.position)
    }

    pub fn parse(&self, file: &str) -> starlark::Result<AstModule> {
        let text: String = self
            .host
            .ask(&Out::ReadStar { file })
            .map_err(starlark::Error::new_other)?;
        AstModule::parse(file, text, &Self::dialect())
    }

    /// The frozen module of the helper at `path`, evaluated on its first load.
    fn module(&self, path: &str) -> starlark::Result<FrozenModule> {
        if let Some(module) = self.modules.borrow().get(path) {
            return Ok(module.clone());
        }
        if let Some(start) = self.loading.borrow().iter().position(|file| file == path) {
            let mut cycle = self.loading.borrow()[start..].to_vec();
            cycle.push(path.to_string());
            return Err(starlark::Error::new_other(anyhow::anyhow!(
                "these files load each other in a cycle: {}",
                cycle.join(" -> ")
            )));
        }
        self.loading.borrow_mut().push(path.to_string());
        let module = self.evaluate_helper(path);
        self.loading.borrow_mut().pop();
        let module = module?;
        self.modules
            .borrow_mut()
            .insert(path.to_string(), module.clone());
        Ok(module)
    }

    fn evaluate_helper(&self, path: &str) -> starlark::Result<FrozenModule> {
        // A helper that can't be read or parsed is the loading file's error, at its `load()`.
        let ast = self.parse(path)?;
        self.run_helper(path, ast).inspect_err(|error| {
            // The innermost helper that failed records itself first.
            self.failed_in.borrow_mut().get_or_insert_with(|| {
                let line = error
                    .span()
                    .filter(|span| span.filename() == path)
                    .map(|span| span.resolve_span().begin.line + 1);
                (path.to_string(), line)
            });
        })
    }

    fn run_helper(&self, path: &str, ast: AstModule) -> starlark::Result<FrozenModule> {
        Module::with_temp_heap(|module| {
            {
                let at = At {
                    loader: self,
                    file: path.to_string(),
                };
                let context = Context {
                    loader: self,
                    registrations: None,
                };
                let mut eval = Evaluator::new(&module);
                eval::configure(&mut eval, &at).map_err(starlark::Error::new_other)?;
                eval.extra = Some(&context);
                eval.eval_module(ast, &self.globals)?;
            }
            let name = FrozenHeapName::User(Box::new(path.to_string()));
            Ok(module.freeze_named(name)?)
        })
    }
}

/// The file `spec` names when `from` loads it, from the config directory.
fn resolve(from: &str, spec: &str) -> Result<String> {
    if !spec.ends_with(".star") {
        bail!("`load(\"{spec}\")`: a load names a `.star` file");
    }
    let (mut parts, rest): (Vec<&str>, &str) = match spec.strip_prefix("//") {
        Some(rest) => (Vec::new(), rest),
        None if spec.starts_with('/') => {
            bail!("`load(\"{spec}\")`: name a file from the config directory with `//`")
        }
        None => {
            let mut parts: Vec<&str> = from.split('/').collect();
            parts.pop();
            (parts, spec)
        }
    };
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.pop().is_some() => {}
            ".." => bail!(
                "`load(\"{spec}\")` leaves the config directory: a load names a file inside it"
            ),
            part => parts.push(part),
        }
    }
    Ok(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::resolve;

    #[test]
    fn a_load_resolves_inside_the_config_directory() {
        assert_eq!(resolve("jobs.star", "//lib/a.star").unwrap(), "lib/a.star");
        assert_eq!(resolve("lib/a.star", "b.star").unwrap(), "lib/b.star");
        assert_eq!(resolve("lib/a.star", "../c.star").unwrap(), "c.star");
        assert!(resolve("lib/a.star", "../../c.star").is_err());
        assert!(resolve("jobs.star", "/etc/x.star").is_err());
        assert!(resolve("jobs.star", "//lib/a.yml").is_err());
    }
}
