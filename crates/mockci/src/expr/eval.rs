//! Evaluation of parsed expressions against the contexts of a running job.

use super::functions;
use super::parser::{BinaryOp, Expr};
use super::value::{Value, loose_compare, loose_equals};
use anyhow::{Result, bail};
use std::cmp::Ordering;
use std::path::PathBuf;

/// Whether everything before this point succeeded: earlier steps (for a step's `if`) or every
/// job it depends on, directly or not (for a job's `if`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Success,
    /// Something failed: `failure()` is true.
    Failure,
    /// Something was skipped or cancelled and nothing failed: `success()` and `failure()` are
    /// both false.
    Incomplete,
}

/// The contexts an expression can read, plus what status functions and `hashFiles` need.
#[derive(Debug, Clone)]
pub struct Scope {
    /// An object holding `github`, `env`, `steps`, `needs`, `runner`, `secrets`, `vars`,
    /// `matrix`, `inputs` and `job`.
    pub contexts: Value,
    pub status: Status,
    /// `cancelled()`: true in a job's `if` once the run is cancelled, and in the steps of a job
    /// that was running when it was.
    pub cancelled: bool,
    /// Where `hashFiles` looks; None where GitHub doesn't allow it (job-level `if`).
    pub workspace: Option<PathBuf>,
}

pub fn evaluate(expr: &Expr, scope: &Scope) -> Result<Value> {
    Ok(match expr {
        Expr::Null => Value::Null,
        Expr::Bool(b) => Value::Bool(*b),
        Expr::Number(n) => Value::Number(*n),
        Expr::String(s) => Value::String(s.clone()),
        Expr::Context(name) => {
            let value = scope.contexts.get(name);
            if value == Value::Null && !is_known_context(name) {
                bail!("unrecognized named-value `{name}`");
            }
            value
        }
        Expr::Property(target, name) => evaluate(target, scope)?.get(name),
        Expr::Index(target, index) => evaluate(target, scope)?.index(&evaluate(index, scope)?),
        Expr::Filter(target) => {
            let items = match evaluate(target, scope)? {
                // A filter of a filtered array takes each item's children.
                Value::Array(items)
                    if matches!(**target, Expr::Filter(_) | Expr::FilteredProperty(..)) =>
                {
                    items
                        .into_iter()
                        .flat_map(|item| match item {
                            Value::Array(children) => children,
                            Value::Object(children) => children.into_values().collect(),
                            _ => Vec::new(),
                        })
                        .collect()
                }
                Value::Array(items) => items,
                Value::Object(entries) => entries.into_values().collect(),
                _ => Vec::new(),
            };
            Value::Array(items)
        }
        Expr::FilteredProperty(target, name) => match evaluate(target, scope)? {
            Value::Array(items) => Value::Array(
                items
                    .iter()
                    .filter_map(|item| match item {
                        Value::Object(entries) => entries.get(name).cloned(),
                        _ => None,
                    })
                    .collect(),
            ),
            _ => Value::Array(Vec::new()),
        },
        Expr::Not(inner) => Value::Bool(!evaluate(inner, scope)?.is_truthy()),
        Expr::Binary(left, BinaryOp::And, right) => {
            let left = evaluate(left, scope)?;
            if left.is_truthy() {
                evaluate(right, scope)?
            } else {
                left
            }
        }
        Expr::Binary(left, BinaryOp::Or, right) => {
            let left = evaluate(left, scope)?;
            if left.is_truthy() {
                left
            } else {
                evaluate(right, scope)?
            }
        }
        Expr::Binary(left, op, right) => {
            let left = evaluate(left, scope)?;
            let right = evaluate(right, scope)?;
            let result = match op {
                BinaryOp::Eq => loose_equals(&left, &right),
                BinaryOp::Ne => !loose_equals(&left, &right),
                BinaryOp::Lt => loose_compare(&left, &right) == Some(Ordering::Less),
                BinaryOp::Le => matches!(
                    loose_compare(&left, &right),
                    Some(Ordering::Less | Ordering::Equal)
                ),
                BinaryOp::Gt => loose_compare(&left, &right) == Some(Ordering::Greater),
                BinaryOp::Ge => matches!(
                    loose_compare(&left, &right),
                    Some(Ordering::Greater | Ordering::Equal)
                ),
                BinaryOp::And | BinaryOp::Or => unreachable!("handled above"),
            };
            Value::Bool(result)
        }
        Expr::Call(name, args) => {
            let values = args
                .iter()
                .map(|arg| evaluate(arg, scope))
                .collect::<Result<Vec<_>>>()?;
            functions::call(name, &values, scope)?
        }
    })
}

fn is_known_context(name: &str) -> bool {
    matches!(
        name,
        "github"
            | "env"
            | "vars"
            | "job"
            | "jobs"
            | "steps"
            | "runner"
            | "secrets"
            | "strategy"
            | "matrix"
            | "needs"
            | "inputs"
    )
}

/// Every context name `expr` reads, into `found`.
pub fn contexts(expr: &Expr, found: &mut std::collections::BTreeSet<String>) {
    match expr {
        Expr::Context(name) => {
            found.insert(name.clone());
        }
        Expr::Call(_, args) => args.iter().for_each(|arg| contexts(arg, found)),
        Expr::Property(target, _)
        | Expr::FilteredProperty(target, _)
        | Expr::Filter(target)
        | Expr::Not(target) => contexts(target, found),
        Expr::Index(target, index) => {
            contexts(target, found);
            contexts(index, found);
        }
        Expr::Binary(left, _, right) => {
            contexts(left, found);
            contexts(right, found);
        }
        Expr::Null | Expr::Bool(_) | Expr::Number(_) | Expr::String(_) => {}
    }
}

/// True when the expression calls a status function, which turns off the implicit `success()`.
pub fn uses_status_function(expr: &Expr) -> bool {
    match expr {
        Expr::Call(name, args) => {
            matches!(
                name.as_str(),
                "success" | "failure" | "always" | "cancelled"
            ) || args.iter().any(uses_status_function)
        }
        Expr::Property(target, _) | Expr::FilteredProperty(target, _) | Expr::Filter(target) => {
            uses_status_function(target)
        }
        Expr::Index(target, index) => uses_status_function(target) || uses_status_function(index),
        Expr::Not(inner) => uses_status_function(inner),
        Expr::Binary(left, _, right) => uses_status_function(left) || uses_status_function(right),
        Expr::Null | Expr::Bool(_) | Expr::Number(_) | Expr::String(_) | Expr::Context(_) => false,
    }
}
