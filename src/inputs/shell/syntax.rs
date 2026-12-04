//! Shell syntax, as far as finding commands needs it.

/// Every word of the text, split on whitespace, quotes and shell punctuation.
pub(super) fn all_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || "'\"`;|&(){}<>=,$".contains(c))
        .filter(|word| !word.is_empty())
}

/// The line split where a new command can start: at `;`, `&&`, `||`, `|`, `&`, parentheses,
/// braces and backticks outside quotes, and at command substitutions inside double quotes.
/// Text in quotes is otherwise literal. Each segment comes with the punctuation before it
/// (`&&`, `||`, `;`, `|`, `(`), which says whether it always runs.
pub(super) fn segments(line: &str) -> Vec<Segment> {
    let line = line.replace(">&", "> ").replace("&>", "> ");
    let mut segments = vec![String::new()];
    let mut befores = vec![String::new()];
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
            if segments.last().expect("never empty").trim().is_empty() {
                segments.last_mut().expect("never empty").clear();
            } else {
                segments.push(String::new());
                befores.push(String::new());
            }
            befores.last_mut().expect("never empty").push(c);
        } else {
            segments.last_mut().expect("never empty").push(c);
        }
    }
    segments
        .into_iter()
        .zip(befores)
        .filter(|(text, _)| !text.trim().is_empty())
        .map(|(text, before)| Segment { text, before })
        .collect()
}

/// A piece of a line where a command can start.
pub(super) struct Segment {
    pub text: String,
    /// The punctuation between the previous segment and this one.
    pub before: String,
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

pub(super) fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

pub(super) fn is_redirect_operator(word: &str) -> bool {
    let operator = word.trim_start_matches(|c: char| c.is_ascii_digit());
    matches!(operator, ">" | ">>" | "<" | "<<<")
}

/// A segment's words, split on whitespace outside quotes, with the quotes removed. An
/// unclosed quote runs to the end.
pub(super) fn words(segment: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    let mut chars = segment.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some('"') | None, '\\') => {
                if let Some(next) = chars.next() {
                    word.get_or_insert_with(String::new).push(next);
                }
            }
            (Some(_), c) => word.get_or_insert_with(String::new).push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_with(String::new);
            }
            (None, c) if c.is_whitespace() => words.extend(word.take()),
            (None, c) => word.get_or_insert_with(String::new).push(c),
        }
    }
    words.extend(word);
    words.retain(|word| !word.is_empty());
    words
}
