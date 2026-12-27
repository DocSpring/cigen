//! A matrix instance's conditions that are constant once its values are filled in (#1068): a
//! step written `if: ${{ matrix.name == 'aws-lc' }}` reads `'aws-lc' == 'aws-lc'` in one instance
//! and `'ring' == 'aws-lc'` in another. actionlint rejects a constant condition, so cigen folds
//! it: always true drops the `if:`, and always false drops the step from that instance, which
//! then hashes only the steps it runs.
//!
//! Only a small grammar folds: string literals (`'…'`, `''` for a quote), `true` and `false`,
//! `==`, `!=`, `!`, `&&`, `||` and parentheses, optionally inside one `${{ … }}`. Anything else (a
//! context, a function call, a number, `null`, text around the expression) leaves the condition as
//! written. The semantics are GitHub's: `==` between strings ignores case, `&&` and `||` give one of
//! their operands, and an empty string is false. Comparing a string with a boolean converts both
//! to numbers in GitHub, so it isn't folded.

/// A literal value of the grammar.
#[derive(Debug, Clone, PartialEq)]
enum Literal {
    Text(String),
    Bool(bool),
}

impl Literal {
    fn truthy(&self) -> bool {
        match self {
            Literal::Text(text) => !text.is_empty(),
            Literal::Bool(value) => *value,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Literal(Literal),
    Eq,
    Ne,
    Not,
    And,
    Or,
    Open,
    Close,
}

/// Whether `condition` is always true (`Some(true)`) or always false (`Some(false)`), or `None`
/// when it isn't a constant of the grammar.
pub fn constant(condition: &str) -> Option<bool> {
    let text = condition.trim();
    let inner = match text.strip_prefix("${{") {
        Some(rest) => {
            let inner = rest.strip_suffix("}}")?;
            if inner.contains("${{") || inner.contains("}}") {
                return None;
            }
            inner
        }
        None if text.contains("${{") => return None,
        None => text,
    };
    let tokens = tokens(inner)?;
    let mut parser = Parser { tokens, at: 0 };
    let value = parser.or()?;
    (parser.at == parser.tokens.len()).then(|| value.truthy())
}

fn tokens(text: &str) -> Option<Vec<Token>> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        match c {
            ' ' | '\t' | '\n' | '\r' => at += 1,
            '\'' => {
                let mut literal = String::new();
                at += 1;
                loop {
                    match chars.get(at) {
                        None => return None,
                        Some('\'') if chars.get(at + 1) == Some(&'\'') => {
                            literal.push('\'');
                            at += 2;
                        }
                        Some('\'') => {
                            at += 1;
                            break;
                        }
                        Some(other) => {
                            literal.push(*other);
                            at += 1;
                        }
                    }
                }
                tokens.push(Token::Literal(Literal::Text(literal)));
            }
            '=' if next == Some('=') => {
                tokens.push(Token::Eq);
                at += 2;
            }
            '!' if next == Some('=') => {
                tokens.push(Token::Ne);
                at += 2;
            }
            '!' => {
                tokens.push(Token::Not);
                at += 1;
            }
            '&' if next == Some('&') => {
                tokens.push(Token::And);
                at += 2;
            }
            '|' if next == Some('|') => {
                tokens.push(Token::Or);
                at += 2;
            }
            '(' => {
                tokens.push(Token::Open);
                at += 1;
            }
            ')' => {
                tokens.push(Token::Close);
                at += 1;
            }
            _ if c.is_ascii_alphabetic() => {
                let start = at;
                while at < chars.len()
                    && (chars[at].is_ascii_alphanumeric() || "_-.".contains(chars[at]))
                {
                    at += 1;
                }
                // Only the two boolean words: anything else is a context or a function.
                match chars[start..at].iter().collect::<String>().as_str() {
                    "true" => tokens.push(Token::Literal(Literal::Bool(true))),
                    "false" => tokens.push(Token::Literal(Literal::Bool(false))),
                    _ => return None,
                }
            }
            _ => return None,
        }
    }
    Some(tokens)
}

/// GitHub's precedence, loosest first: `||`, `&&`, `==` and `!=`, then `!`.
struct Parser {
    tokens: Vec<Token>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn or(&mut self) -> Option<Literal> {
        let mut left = self.and()?;
        while self.peek() == Some(&Token::Or) {
            self.at += 1;
            let right = self.and()?;
            left = if left.truthy() { left } else { right };
        }
        Some(left)
    }

    fn and(&mut self) -> Option<Literal> {
        let mut left = self.equality()?;
        while self.peek() == Some(&Token::And) {
            self.at += 1;
            let right = self.equality()?;
            left = if left.truthy() { right } else { left };
        }
        Some(left)
    }

    fn equality(&mut self) -> Option<Literal> {
        let mut left = self.unary()?;
        while let Some(op @ (Token::Eq | Token::Ne)) = self.peek().cloned() {
            self.at += 1;
            let right = self.unary()?;
            let equal = match (&left, &right) {
                (Literal::Text(a), Literal::Text(b)) => a.to_lowercase() == b.to_lowercase(),
                (Literal::Bool(a), Literal::Bool(b)) => a == b,
                // GitHub compares a string and a boolean as numbers: not folded.
                _ => return None,
            };
            left = Literal::Bool(if op == Token::Eq { equal } else { !equal });
        }
        Some(left)
    }

    fn unary(&mut self) -> Option<Literal> {
        match self.peek().cloned()? {
            Token::Not => {
                self.at += 1;
                Some(Literal::Bool(!self.unary()?.truthy()))
            }
            Token::Open => {
                self.at += 1;
                let value = self.or()?;
                if self.peek() != Some(&Token::Close) {
                    return None;
                }
                self.at += 1;
                Some(value)
            }
            Token::Literal(literal) => {
                self.at += 1;
                Some(literal)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::constant;

    #[test]
    fn literals_fold_as_github_reads_them() {
        for (condition, expected) in [
            ("${{ 'aws-lc' == 'aws-lc' }}", true),
            ("${{ 'ring' == 'aws-lc' }}", false),
            // GitHub's string comparison ignores case.
            ("${{ 'Ring' == 'ring' }}", true),
            ("${{ 'Ring' != 'ring' }}", false),
            ("'linux' != ''", true),
            ("${{ !('a' == 'b') }}", true),
            ("${{ 'a' == 'a' && 'b' == 'c' }}", false),
            ("${{ 'a' == 'b' || 'c' == 'c' }}", true),
            ("${{ true }}", true),
            ("false", false),
            ("${{ !true }}", false),
            ("${{ '' }}", false),
            ("${{ 'x' }}", true),
            ("${{ 'it''s' == 'IT''S' }}", true),
            // `&&` binds tighter than `||`.
            ("${{ 'a' == 'a' || 'a' == 'b' && 'c' == 'd' }}", true),
            ("${{ true == true }}", true),
        ] {
            assert_eq!(constant(condition), Some(expected), "{condition}");
        }
    }

    #[test]
    fn anything_else_is_left_as_written() {
        for condition in [
            "${{ github.ref == 'refs/heads/main' }}",
            "${{ success() && 'a' == 'a' }}",
            "${{ 'a' == 'a' }} && extra",
            "prefix ${{ 'a' == 'a' }}",
            "${{ 1 == 1 }}",
            "${{ null }}",
            "${{ 'true' == true }}",
            "${{ ('a' == 'a' }}",
            "${{ 'unterminated }}",
            "${{ always() }}",
            "matrix.os == 'linux'",
            "",
        ] {
            assert_eq!(constant(condition), None, "{condition}");
        }
    }
}
