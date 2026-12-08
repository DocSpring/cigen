//! What a job's own `if` says about its skips, for the gate (`cigen::gate`).
//!
//! The condition is parsed as GitHub's expression syntax (`&&`, `||`, `!`, parentheses), with
//! each other operand (a comparison, a call such as `contains(…)`) left as an unknown that may be
//! true or false. GitHub puts `success() &&` before a condition that calls no status function
//! (`planning::condition::status_calls`, which skips string literals). The condition is then
//! evaluated while the run goes on, in two cases:
//!
//! - every need succeeded: if it may be false there, the job skips for its own `if`;
//! - a need skipped and none failed: if it's always true there, the job runs whatever its needs
//!   did (`always()`, `!cancelled()`, `!failure()`).
//!
//! Every assignment of up to [`MAX_ENUMERATED`] unknowns is tried; past that, an unknown is
//! neither true nor false (Kleene's logic), which can only take a condition that's always true for
//! one that may be false when its unknowns depend on each other (`x || !x`). A status function
//! the parser can't see into (`failure() == false`), or a condition it can't parse, is an error:
//! the gate never guesses what one means.

use crate::planning::condition::status_calls;
use anyhow::{Result, bail};

/// How a job's own `if` treats its skips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Own {
    /// It may be false with every need succeeded: it explains any skip of the job.
    MayBeFalse,
    /// It's true with every need succeeded, and false when a need skipped: the job skips with
    /// its needs, as with no `if` at all.
    SkipsWithNeeds,
    /// It's true with every need succeeded and when a need skipped: the job runs past a skipped
    /// need, so only a failed or cancelled one can skip it.
    RunsPastSkippedNeeds,
}

/// Up to this many unknowns, every assignment of them is tried.
const MAX_ENUMERATED: usize = 12;

#[derive(Debug)]
enum Expr {
    Status(Status),
    Literal(bool),
    Unknown(usize),
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone, Copy)]
enum Status {
    Always,
    Success,
    Failure,
    Cancelled,
}

/// The state of the run as the status functions see it.
#[derive(Clone, Copy)]
struct Case {
    success: bool,
    failure: bool,
}

const ALL_SUCCEEDED: Case = Case {
    success: true,
    failure: false,
};
const A_NEED_SKIPPED: Case = Case {
    success: false,
    failure: false,
};

impl Expr {
    /// The value in `case`, with each unknown's value a bit of `unknowns`, or, when that's
    /// `None`, each unknown neither true nor false.
    fn eval(&self, case: Case, unknowns: Option<u32>) -> Option<bool> {
        Some(match self {
            Self::Status(Status::Always) => true,
            Self::Status(Status::Success) => case.success,
            Self::Status(Status::Failure) => case.failure,
            Self::Status(Status::Cancelled) => false,
            Self::Literal(value) => *value,
            Self::Unknown(index) => return unknowns.map(|bits| bits & (1 << index) != 0),
            Self::Not(inner) => !inner.eval(case, unknowns)?,
            Self::And(left, right) => {
                match (left.eval(case, unknowns), right.eval(case, unknowns)) {
                    (Some(false), _) | (_, Some(false)) => false,
                    (Some(true), Some(true)) => true,
                    _ => return None,
                }
            }
            Self::Or(left, right) => {
                match (left.eval(case, unknowns), right.eval(case, unknowns)) {
                    (Some(true), _) | (_, Some(true)) => true,
                    (Some(false), Some(false)) => false,
                    _ => return None,
                }
            }
        })
    }

    /// Whether it's true in `case` whatever its `unknowns` (that many) are.
    fn always_true(&self, case: Case, unknowns: usize) -> bool {
        if unknowns > MAX_ENUMERATED {
            return self.eval(case, None) == Some(true);
        }
        (0..1u32 << unknowns).all(|bits| self.eval(case, Some(bits)) == Some(true))
    }
}

/// How `condition` (a job's own `if`, with or without `${{ }}`) treats the job's skips, or why
/// the gate can't tell.
pub(super) fn own(condition: &str) -> Result<Own> {
    let text = condition.trim();
    let text = text
        .strip_prefix("${{")
        .and_then(|rest| rest.strip_suffix("}}"))
        .unwrap_or(text);
    let mut parser = Parser {
        text: text.as_bytes(),
        at: 0,
        unknowns: Vec::new(),
    };
    let expr = parser.expression();
    parser.skip_space();
    let Some(expr) = expr.filter(|_| parser.at == parser.text.len()) else {
        bail!(
            "cigen_gate can't read the `if` `{condition}`: check its parentheses and quotes, and \
             join conditions with `!`, `&&` and `||`"
        );
    };
    if let Some(operand) = parser.unknowns.iter().find(|operand| lone_logic(operand)) {
        bail!(
            "cigen_gate can't read `{operand}` in the `if` `{condition}`: GitHub's expressions \
             join conditions with `&&` and `||`, never a single `&` or `|`"
        );
    }
    if let Some(operand) = parser
        .unknowns
        .iter()
        .find(|operand| !status_calls(operand).is_empty())
    {
        bail!(
            "cigen_gate can't tell what `{operand}` in the `if` `{condition}` means: write its \
             status functions as conditions of their own, joined by `!`, `&&` and `||` \
             (`!failure()`, not `failure() == false`)"
        );
    }
    let expr = if status_calls(text).is_empty() {
        Expr::And(Box::new(Expr::Status(Status::Success)), Box::new(expr))
    } else {
        expr
    };
    let unknowns = parser.unknowns.len();
    Ok(if !expr.always_true(ALL_SUCCEEDED, unknowns) {
        Own::MayBeFalse
    } else if expr.always_true(A_NEED_SKIPPED, unknowns) {
        Own::RunsPastSkippedNeeds
    } else {
        Own::SkipsWithNeeds
    })
}

/// Whether `operand` holds a single `&` or `|` (not half of `&&` or `||`) outside string
/// literals: GitHub's expressions have neither.
fn lone_logic(operand: &str) -> bool {
    let bytes = operand.as_bytes();
    let mut in_string = false;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'\'' {
            in_string = !in_string;
        } else if !in_string && matches!(byte, b'&' | b'|') {
            if bytes.get(index + 1) != Some(&byte) {
                return true;
            }
            index += 1;
        }
        index += 1;
    }
    false
}

struct Parser<'a> {
    text: &'a [u8],
    at: usize,
    /// Each distinct unknown operand, as written.
    unknowns: Vec<String>,
}

const COMPARISONS: [&str; 6] = ["==", "!=", "<=", ">=", "<", ">"];

impl Parser<'_> {
    fn skip_space(&mut self) {
        while self.text.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip_space();
        if self.text[self.at..].starts_with(token.as_bytes()) {
            self.at += token.len();
            true
        } else {
            false
        }
    }

    /// Whether a comparison starts at `at`, after any spaces.
    fn comparison_at(&self, at: usize) -> bool {
        let rest = &self.text[at.min(self.text.len())..];
        let start = rest
            .iter()
            .position(|byte| !byte.is_ascii_whitespace())
            .unwrap_or(rest.len());
        COMPARISONS
            .iter()
            .any(|op| rest[start..].starts_with(op.as_bytes()))
    }

    fn expression(&mut self) -> Option<Expr> {
        let mut left = self.and()?;
        while self.eat("||") {
            left = Expr::Or(Box::new(left), Box::new(self.and()?));
        }
        Some(left)
    }

    fn and(&mut self) -> Option<Expr> {
        let mut left = self.comparison()?;
        while self.eat("&&") {
            left = Expr::And(Box::new(left), Box::new(self.comparison()?));
        }
        Some(left)
    }

    /// A term, or a comparison of terms, which is one unknown as a whole: `!(x) == y`.
    fn comparison(&mut self) -> Option<Expr> {
        self.skip_space();
        let start = self.at;
        let term = self.unary()?;
        if !self.comparison_at(self.at) {
            return Some(term);
        }
        self.at = start;
        self.operand(true)
    }

    fn unary(&mut self) -> Option<Expr> {
        self.skip_space();
        if self.text[self.at..].starts_with(b"!") && !self.text[self.at..].starts_with(b"!=") {
            self.at += 1;
            return Some(Expr::Not(Box::new(self.unary()?)));
        }
        if self.eat("(") {
            let inner = self.expression()?;
            return self.eat(")").then_some(inner);
        }
        self.operand(false)
    }

    /// Everything up to the next `&&`, `||` or unmatched `)` outside quotes and brackets, and,
    /// unless `comparing`, up to a comparison.
    fn operand(&mut self, comparing: bool) -> Option<Expr> {
        self.skip_space();
        let start = self.at;
        let mut depth = 0usize;
        while let Some(&byte) = self.text.get(self.at) {
            if depth == 0 && !comparing && self.at > start && self.comparison_at(self.at) {
                break;
            }
            match byte {
                b'\'' => {
                    // A quote inside a string is written twice: `''`.
                    self.at += 1;
                    loop {
                        match self.text.get(self.at) {
                            None => return None,
                            Some(b'\'') if self.text.get(self.at + 1) == Some(&b'\'') => {
                                self.at += 2;
                            }
                            Some(b'\'') => break,
                            Some(_) => self.at += 1,
                        }
                    }
                }
                b'(' | b'[' => depth += 1,
                b')' | b']' if depth == 0 => break,
                b')' | b']' => depth -= 1,
                b'&' | b'|' if depth == 0 && self.text.get(self.at + 1) == Some(&byte) => break,
                _ => {}
            }
            self.at += 1;
        }
        if depth != 0 {
            return None;
        }
        let operand = String::from_utf8_lossy(&self.text[start..self.at])
            .trim()
            .to_string();
        if operand.is_empty() {
            return None;
        }
        let flat: String = operand
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();
        Some(match flat.as_str() {
            "always()" => Expr::Status(Status::Always),
            "success()" => Expr::Status(Status::Success),
            "failure()" => Expr::Status(Status::Failure),
            "cancelled()" => Expr::Status(Status::Cancelled),
            "true" => Expr::Literal(true),
            "false" => Expr::Literal(false),
            _ => {
                let index = match self.unknowns.iter().position(|seen| *seen == operand) {
                    Some(index) => index,
                    None => {
                        self.unknowns.push(operand);
                        self.unknowns.len() - 1
                    }
                };
                Expr::Unknown(index)
            }
        })
    }
}
