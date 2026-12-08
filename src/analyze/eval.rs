//! Rule expressions are CEL (the Common Expression Language): data, not code, with no I/O and
//! no unbounded loops, so every expression ends. There's no cost limit, though: nested
//! comprehensions over long lists can take a long time, so a rule's review checks its cost.
//! Facts go in as the variables `repo`, `workflow`, `job` and `step`, every scalar a string:
//! `==` between a string and a number is false, not an error (`job.timeout_minutes == "30"`).
//! Templates put `%{expr}` values into edit paths and values; an expression ends at the first
//! `}`, so it can't hold one.

use anyhow::{Result, anyhow, bail};
use cel::{Context, Program, Value};
use serde_json::Value as Json;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// A compiled expression, or the error that says where it's wrong.
pub fn compile(expression: &str) -> Result<Program> {
    Program::compile(expression).map_err(|error| anyhow!("CEL `{expression}`: {error}"))
}

/// Facts as a CEL value, converted once and shared (CEL values are reference-counted).
pub fn to_cel(facts: &Json) -> Result<Value> {
    cel::to_value(facts).map_err(|error| anyhow!("converting facts: {error}"))
}

/// Each expression compiled once per run.
#[derive(Default)]
pub struct Programs {
    compiled: RefCell<BTreeMap<String, Rc<Program>>>,
}

impl Programs {
    fn get(&self, expression: &str) -> Result<Rc<Program>> {
        if let Some(program) = self.compiled.borrow().get(expression) {
            return Ok(program.clone());
        }
        let program = Rc::new(compile(expression)?);
        self.compiled
            .borrow_mut()
            .insert(expression.to_string(), program.clone());
        Ok(program)
    }
}

/// The variables an expression sees (`repo`, `workflow`, `job`, `step`), bound once per node.
pub struct Scope<'p> {
    context: Context<'static, 'static>,
    programs: &'p Programs,
}

impl<'p> Scope<'p> {
    pub fn new(programs: &'p Programs, vars: &[(&'static str, &Value)]) -> Self {
        let mut context = Context::default();
        for (name, value) in vars {
            context.add_variable_from_value(*name, (*value).clone());
        }
        Self { context, programs }
    }

    fn value(&self, expression: &str) -> Result<Value> {
        self.programs
            .get(expression)?
            .execute(&self.context)
            .map_err(|error| anyhow!("CEL `{expression}`: {error}"))
    }

    /// Whether `expression` is true here. Anything but a boolean is an error.
    pub fn test(&self, expression: &str) -> Result<bool> {
        match self.value(expression)? {
            Value::Bool(result) => Ok(result),
            other => bail!("CEL `{expression}` gave {other:?}, not true or false"),
        }
    }

    /// `template` with each `%{expr}` replaced by its value: a string as it is, a number or a
    /// boolean as text. A list or map is an error, since its order isn't the rule's to pick.
    pub fn render(&self, template: &str) -> Result<String> {
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(start) = rest.find("%{") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let Some(end) = after.find('}') else {
                bail!("template `{template}` has a `%{{` with no `}}`");
            };
            out.push_str(&match self.value(&after[..end])? {
                Value::String(text) => text.to_string(),
                Value::Int(number) => number.to_string(),
                Value::UInt(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                other => bail!("template `{template}`: `{}` gave {other:?}", &after[..end]),
            });
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }
}
