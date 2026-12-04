//! Shell syntax, as far as finding commands needs it.

/// Every word of the text, split on whitespace, quotes and shell punctuation.
pub(super) fn all_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || "'\"`;|&(){}<>=,$".contains(c))
        .filter(|word| !word.is_empty())
}

/// The line split where a new command can start: at `;`, `&&`, `||`, `|`, `&`, parentheses,
/// braces and backticks outside quotes, and at command substitutions inside double quotes.
/// Text in quotes is otherwise literal.
pub(super) fn segments(line: &str) -> Vec<String> {
    let line = line.replace(">&", "> ").replace("&>", "> ");
    let mut segments = vec![String::new()];
    let mut quote: Option<char> = None;
    let mut substitutions = 0usize;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '$' && quote != Some('\'') && chars.peek() == Some(&'{') {
            // `${NAME}` is a variable, not a brace group.
            let segment = segments.last_mut().expect("never empty");
            segment.push(c);
            for inner in chars.by_ref() {
                segment.push(inner);
                if inner == '}' {
                    break;
                }
            }
            continue;
        }
        let split = match (quote, c) {
            (Some('\''), '\'') => {
                quote = None;
                false
            }
            (Some('\''), _) => false,
            (Some('"'), '"') => {
                quote = None;
                false
            }
            (Some('"'), '$') if chars.peek() == Some(&'(') => {
                chars.next();
                substitutions += 1;
                true
            }
            (Some('"'), ')') if substitutions > 0 => {
                substitutions -= 1;
                true
            }
            (Some('"'), '`') => true,
            (Some(_), _) => false,
            (None, '\'' | '"') => {
                quote = Some(c);
                false
            }
            (None, '$') if chars.peek() == Some(&'(') => {
                chars.next();
                substitutions += 1;
                true
            }
            (None, ')') => {
                substitutions = substitutions.saturating_sub(1);
                true
            }
            (None, ';' | '|' | '&' | '(' | '{' | '}' | '`') => true,
            (None, _) => false,
        };
        if split {
            segments.push(String::new());
        } else {
            segments.last_mut().expect("never empty").push(c);
        }
    }
    segments.retain(|segment| !segment.trim().is_empty());
    segments
}

/// The line up to a `#` that starts a word outside quotes.
pub(super) fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut previous = ' ';
    for (index, c) in line.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == '#' && previous.is_whitespace() => return &line[..index],
            None => {}
        }
        previous = c;
    }
    line
}

/// The terminator of a heredoc that starts on this line (`<<EOF`, `<<-'EOF'`).
pub(super) fn heredoc_tag(line: &str) -> Option<String> {
    let after = line.split("<<").nth(1)?;
    let after = after.strip_prefix('-').unwrap_or(after).trim_start();
    let tag: String = after
        .trim_start_matches(['\'', '"'])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    (!tag.is_empty()).then_some(tag)
}

pub(super) fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

pub(super) fn is_redirect_operator(word: &str) -> bool {
    let operator = word.trim_start_matches(|c: char| c.is_ascii_digit());
    matches!(operator, ">" | ">>" | "<" | "<<<")
}
