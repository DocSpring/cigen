//! What a job's own `if` says about its skips, for the gate (`cigen::gate`).
//!
//! The condition is parsed as GitHub's expression syntax (`&&`, `||`, `!`, parentheses), with
//! each other operand (a comparison, a call such as `contains(…)`) left as an unknown that may be
//! true or false. GitHub puts `success() &&` before a condition that calls no status function.
//! The condition is then evaluated while the run goes on, in two cases:
//!
//! - every need succeeded: if it may be false there, the job skips for its own `if`;
//! - a need skipped and none failed: if it's always true there, the job runs whatever its needs
//!   did (`always()`, `!cancelled()`, `!failure()`), so no need's skip explains its own.

/// How a job's own `if` treats its skips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Own {
    /// It may be false with every need succeeded: it explains any skip of the job.
    MayBeFalse,
    /// It's true with every need succeeded, and false when a need skipped: the job skips with
    /// its needs, as with no `if` at all.
    SkipsWithNeeds,
    /// It's true with every need succeeded and when a need skipped: the job runs past a skipped
    /// need, so no need's skip explains its own.
    RunsPastSkippedNeeds,
}

/// More unknowns than this and the condition counts as one that may be false.
const MAX_UNKNOWNS: usize = 8;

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
    fn eval(&self, case: Case, unknowns: u32) -> bool {
        match self {
            Self::Status(Status::Always) => true,
            Self::Status(Status::Success) => case.success,
            Self::Status(Status::Failure) => case.failure,
            Self::Status(Status::Cancelled) => false,
            Self::Literal(value) => *value,
            Self::Unknown(index) => unknowns & (1 << index) != 0,
            Self::Not(inner) => !inner.eval(case, unknowns),
            Self::And(left, right) => left.eval(case, unknowns) && right.eval(case, unknowns),
            Self::Or(left, right) => left.eval(case, unknowns) || right.eval(case, unknowns),
        }
    }
}

/// How `condition` (a job's own `if`, with or without `${{ }}`) treats the job's skips. One that
/// can't be parsed may be false.
pub(super) fn own(condition: &str) -> Own {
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
    let Some(expr) = parser.expression() else {
        return Own::MayBeFalse;
    };
    parser.skip_space();
    if parser.at != parser.text.len() || parser.unknowns.len() > MAX_UNKNOWNS {
        return Own::MayBeFalse;
    }
    let flat: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    let calls_status = ["always(", "success(", "failure(", "cancelled("]
        .iter()
        .any(|call| flat.contains(call));
    let expr = if calls_status {
        expr
    } else {
        Expr::And(Box::new(Expr::Status(Status::Success)), Box::new(expr))
    };
    let assignments = 0..1u32 << parser.unknowns.len();
    if !assignments
        .clone()
        .all(|unknowns| expr.eval(ALL_SUCCEEDED, unknowns))
    {
        Own::MayBeFalse
    } else if assignments
        .into_iter()
        .all(|unknowns| expr.eval(A_NEED_SKIPPED, unknowns))
    {
        Own::RunsPastSkippedNeeds
    } else {
        Own::SkipsWithNeeds
    }
}

struct Parser<'a> {
    text: &'a [u8],
    at: usize,
    /// Each distinct unknown operand, without whitespace.
    unknowns: Vec<String>,
}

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

    fn expression(&mut self) -> Option<Expr> {
        let mut left = self.and()?;
        while self.eat("||") {
            left = Expr::Or(Box::new(left), Box::new(self.and()?));
        }
        Some(left)
    }

    fn and(&mut self) -> Option<Expr> {
        let mut left = self.unary()?;
        while self.eat("&&") {
            left = Expr::And(Box::new(left), Box::new(self.unary()?));
        }
        Some(left)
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
        self.operand()
    }

    /// Everything up to the next `&&`, `||` or unmatched `)` outside quotes and brackets.
    fn operand(&mut self) -> Option<Expr> {
        self.skip_space();
        let start = self.at;
        let mut depth = 0usize;
        while let Some(&byte) = self.text.get(self.at) {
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
        let operand: String = String::from_utf8_lossy(&self.text[start..self.at])
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if operand.is_empty() {
            return None;
        }
        Some(match operand.to_ascii_lowercase().as_str() {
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
