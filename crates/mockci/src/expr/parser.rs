//! Pratt parser for GitHub Actions expressions.

use super::lexer::{Token, tokenize};
use anyhow::{Result, bail};

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    /// A context name such as `github` or `steps`.
    Context(String),
    Property(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    /// An object filter, `target.*`: an object's values, or an array's items (a filtered array's
    /// items' children), as an array.
    Filter(Box<Expr>),
    /// A property of each item of a filtered array (`needs.*.result`), leaving out the items
    /// that don't have it.
    FilteredProperty(Box<Expr>, String),
    Call(String, Vec<Expr>),
    Not(Box<Expr>),
    Binary(Box<Expr>, BinaryOp, Box<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinaryOp {
    And,
    Or,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

pub fn parse(source: &str) -> Result<Expr> {
    let tokens = tokenize(source)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        source,
    };
    let expr = parser.expression(0)?;
    if parser.pos != parser.tokens.len() {
        bail!(
            "unexpected `{:?}` in expression `{source}`",
            parser.tokens[parser.pos]
        );
    }
    Ok(expr)
}

struct Parser<'a> {
    tokens: Vec<Token>,
    pos: usize,
    source: &'a str,
}

fn precedence(op: BinaryOp) -> u8 {
    match op {
        BinaryOp::Or => 1,
        BinaryOp::And => 2,
        BinaryOp::Eq | BinaryOp::Ne => 3,
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => 4,
    }
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).cloned();
        self.pos += 1;
        token
    }

    fn expect(&mut self, expected: &Token) -> Result<()> {
        match self.next() {
            Some(ref token) if token == expected => Ok(()),
            other => bail!(
                "expected `{expected:?}`, found `{other:?}` in expression `{}`",
                self.source
            ),
        }
    }

    fn expression(&mut self, min_precedence: u8) -> Result<Expr> {
        let mut left = self.unary()?;
        while let Some(Token::Op(op)) = self.peek().cloned() {
            let prec = precedence(op);
            if prec <= min_precedence {
                break;
            }
            self.pos += 1;
            let right = self.expression(prec)?;
            left = Expr::Binary(Box::new(left), op, Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr> {
        if self.peek() == Some(&Token::Not) {
            self.pos += 1;
            return Ok(Expr::Not(Box::new(self.unary()?)));
        }
        let primary = self.primary()?;
        self.postfix(primary)
    }

    fn primary(&mut self) -> Result<Expr> {
        match self.next() {
            Some(Token::Null) => Ok(Expr::Null),
            Some(Token::Bool(b)) => Ok(Expr::Bool(b)),
            Some(Token::Number(n)) => Ok(Expr::Number(n)),
            Some(Token::String(s)) => Ok(Expr::String(s)),
            Some(Token::LParen) => {
                let inner = self.expression(0)?;
                self.expect(&Token::RParen)?;
                Ok(inner)
            }
            Some(Token::Ident(name)) if self.peek() == Some(&Token::LParen) => {
                self.pos += 1;
                let mut args = Vec::new();
                if self.peek() != Some(&Token::RParen) {
                    loop {
                        args.push(self.expression(0)?);
                        if self.peek() == Some(&Token::Comma) {
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                }
                self.expect(&Token::RParen)?;
                Ok(Expr::Call(name.to_ascii_lowercase(), args))
            }
            Some(Token::Ident(name)) => Ok(Expr::Context(name.to_ascii_lowercase())),
            other => bail!("unexpected `{other:?}` in expression `{}`", self.source),
        }
    }

    fn postfix(&mut self, mut expr: Expr) -> Result<Expr> {
        // After `.*`, property access applies to each item.
        let mut filtered = false;
        loop {
            match self.peek() {
                Some(Token::Dot) => {
                    self.pos += 1;
                    match self.next() {
                        Some(Token::Ident(name)) if filtered => {
                            expr = Expr::FilteredProperty(Box::new(expr), name)
                        }
                        Some(Token::Ident(name)) => expr = Expr::Property(Box::new(expr), name),
                        Some(Token::Star) => {
                            filtered = true;
                            expr = Expr::Filter(Box::new(expr));
                        }
                        other => bail!(
                            "expected a property name after `.`, found `{other:?}` in `{}`",
                            self.source
                        ),
                    }
                }
                Some(Token::LBracket) if filtered => bail!(
                    "indexing a filtered array (`.*[...]`) isn't supported by mockci: `{}`",
                    self.source
                ),
                Some(Token::LBracket) => {
                    self.pos += 1;
                    let index = self.expression(0)?;
                    self.expect(&Token::RBracket)?;
                    expr = Expr::Index(Box::new(expr), Box::new(index));
                }
                _ => return Ok(expr),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_property_access_with_hyphens() {
        let expr = parse("steps.job_skip_cache.outputs.cache-hit != 'true'").unwrap();
        let Expr::Binary(left, BinaryOp::Ne, right) = expr else {
            panic!("expected a comparison");
        };
        assert_eq!(*right, Expr::String("true".into()));
        assert!(matches!(*left, Expr::Property(_, ref name) if name == "cache-hit"));
    }

    #[test]
    fn and_binds_tighter_than_or() {
        let expr = parse("a || b && c").unwrap();
        assert!(matches!(expr, Expr::Binary(_, BinaryOp::Or, _)));
    }

    #[test]
    fn rejects_trailing_tokens() {
        assert!(parse("a b").is_err());
    }
}
