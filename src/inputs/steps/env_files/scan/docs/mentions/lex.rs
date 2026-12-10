//! A line of shell, lexed for the mention judge: quotes, command substitutions, commands and
//! pipeline stages.

/// A command substitution (`$(…)`, `<(…)`, `>(…)` or backquotes) in a line: `open` is where
/// it starts, `start..end` its content.
pub(super) struct Region {
    pub(super) open: usize,
    pub(super) start: usize,
    pub(super) end: usize,
}

/// A line, lexed: `shape` holds each byte inside quotes as `q`, so whitespace and operators
/// there don't split words.
pub(super) struct Line<'a> {
    pub(super) text: &'a str,
    pub(super) shape: Vec<u8>,
    pub(super) regions: Vec<Region>,
}

#[derive(Clone, Copy, PartialEq)]
enum Quote {
    None,
    Single,
    Double,
}

impl<'a> Line<'a> {
    pub(super) fn lex(text: &'a str) -> Self {
        let bytes = text.as_bytes();
        let mut shape = bytes.to_vec();
        let mut regions = Vec::new();
        // Open substitutions (and groups, whose `)` closes nothing): where each opened, whether
        // it's a substitution, and the quoting outside it.
        let mut stack: Vec<(usize, bool, Quote)> = Vec::new();
        let mut backquote: Option<(usize, Quote)> = None;
        let mut quote = Quote::None;
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            let next = bytes.get(i + 1).copied();
            match quote {
                Quote::Single => {
                    if b == b'\'' {
                        quote = Quote::None;
                    } else {
                        shape[i] = b'q';
                    }
                    i += 1;
                    continue;
                }
                _ if b == b'\\' => {
                    shape[i] = b'q';
                    if i + 1 < bytes.len() {
                        shape[i + 1] = b'q';
                    }
                    i += 2;
                    continue;
                }
                _ if b == b'$' && next == Some(b'(')
                    || quote == Quote::None && matches!(b, b'<' | b'>') && next == Some(b'(') =>
                {
                    stack.push((i, true, quote));
                    quote = Quote::None;
                    i += 2;
                    continue;
                }
                _ if b == b'`' => {
                    match backquote.take() {
                        Some((open, outer)) => {
                            regions.push(Region {
                                open,
                                start: open + 1,
                                end: i,
                            });
                            quote = outer;
                        }
                        None => {
                            backquote = Some((i, quote));
                            quote = Quote::None;
                        }
                    }
                    i += 1;
                    continue;
                }
                Quote::Double => {
                    if b == b'"' {
                        quote = Quote::None;
                    } else {
                        shape[i] = b'q';
                    }
                }
                Quote::None => match b {
                    b'\'' => quote = Quote::Single,
                    b'"' => quote = Quote::Double,
                    b'(' => stack.push((i, false, quote)),
                    b')' => {
                        if let Some((open, substitution, outer)) = stack.pop() {
                            if substitution {
                                regions.push(Region {
                                    open,
                                    start: open + 2,
                                    end: i,
                                });
                            }
                            quote = outer;
                        }
                    }
                    _ => {}
                },
            }
            i += 1;
        }
        // An unclosed substitution runs to the end of the line.
        for (open, substitution, _) in stack {
            if substitution {
                regions.push(Region {
                    open,
                    start: open + 2,
                    end: bytes.len(),
                });
            }
        }
        if let Some((open, _)) = backquote {
            regions.push(Region {
                open,
                start: open + 1,
                end: bytes.len(),
            });
        }
        Line {
            text,
            shape,
            regions,
        }
    }

    /// Whether `pos` is after a `#` that starts a word, outside quotes.
    pub(super) fn commented(&self, pos: usize) -> bool {
        (0..pos.min(self.shape.len())).any(|i| {
            self.shape[i] == b'#' && (i == 0 || matches!(self.shape[i - 1], b' ' | b'\t' | b';'))
        })
    }

    /// The shape of `from..to`, with every substitution inside it masked, so it stays one word.
    pub(super) fn masked(&self, from: usize, to: usize) -> Vec<u8> {
        let mut shape = self.shape.clone();
        for region in &self.regions {
            if region.open >= from && region.end <= to {
                let end = (region.end + 1).min(shape.len());
                shape[region.open..end].fill(b'x');
            }
        }
        shape
    }
}

/// The command (between `;`, `&&`, `||`, `&` and the ends of `from..to`) holding `pos`.
pub(super) fn split(shape: &[u8], from: usize, to: usize, pos: usize) -> (usize, usize) {
    let mut start = from;
    let mut i = from;
    while i < to {
        let width = match (shape[i], shape.get(i + 1).copied()) {
            (b'&', Some(b'&')) | (b'|', Some(b'|')) => 2,
            (b';', _) => 1,
            (b'&', _)
                if i == 0
                    || !matches!(shape[i - 1], b'>' | b'<') && shape.get(i + 1) != Some(&b'>') =>
            {
                1
            }
            _ => 0,
        };
        if width > 0 {
            if pos < i {
                return (start, i);
            }
            start = i + width;
            i += width;
        } else {
            i += 1;
        }
    }
    (start, to)
}

/// The stages of a pipeline (`|` and `|&`).
pub(super) fn stages(shape: &[u8], (from, to): (usize, usize)) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut start = from;
    let mut i = from;
    while i < to {
        if shape[i] == b'|' {
            found.push((start, i));
            i += if shape.get(i + 1) == Some(&b'&') {
                2
            } else {
                1
            };
            start = i;
        } else {
            i += 1;
        }
    }
    found.push((start, to));
    found
}
