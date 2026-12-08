//! The query of mockci's list-workflow-runs endpoint (`crate::api_runs`): the filters it
//! models, strictly parsed, and GitHub's `Link` header, which keeps every one of them.

/// The filters mockci applies.
pub(crate) const MODELLED: [&str; 4] = ["event", "head_sha", "per_page", "page"];

/// The query's `key=value` pairs, percent-decoded. A filter mockci doesn't model, a repeated
/// key or a malformed escape is an error, never ignored.
pub(crate) fn parse_query(query: &str) -> Result<Vec<(String, String)>, String> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (key, value) = (decode(key)?, decode(value)?);
        if !MODELLED.contains(&key.as_str()) {
            return Err(format!(
                "mockci doesn't model the `{key}` query parameter of the workflow runs endpoint (it models {})",
                MODELLED.join(", ")
            ));
        }
        if pairs.iter().any(|(seen, _)| *seen == key) {
            return Err(format!("`{key}` is given twice"));
        }
        pairs.push((key, value));
    }
    Ok(pairs)
}

fn decode(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let hex = text
                    .get(index + 1..index + 3)
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                    .ok_or_else(|| format!("`{text}` has a malformed % escape"))?;
                out.push(hex);
                index += 3;
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| format!("`{text}` isn't UTF-8"))
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// GitHub's `Link` header: absolute URLs keeping every filter, with `page` set; `prev` and
/// `first` after the first page, `next` and `last` before the last.
pub(crate) fn link(
    base: &str,
    query: &[(String, String)],
    page: usize,
    last: usize,
) -> Option<String> {
    let url = |page: usize| {
        let mut pairs: Vec<String> = query
            .iter()
            .filter(|(key, _)| key != "page")
            .map(|(key, value)| format!("{key}={}", encode(value)))
            .collect();
        pairs.push(format!("page={page}"));
        format!("<{base}?{}>", pairs.join("&"))
    };
    let mut parts = Vec::new();
    if page > 1 {
        parts.push(format!("{}; rel=\"prev\"", url(page - 1)));
    }
    if page < last {
        parts.push(format!("{}; rel=\"next\"", url(page + 1)));
        parts.push(format!("{}; rel=\"last\"", url(last)));
    }
    if page > 1 {
        parts.push(format!("{}; rel=\"first\"", url(1)));
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_is_decoded_and_checked() {
        assert_eq!(
            parse_query("event=merge_group&head_sha=%61b").unwrap(),
            [
                ("event".to_string(), "merge_group".to_string()),
                ("head_sha".to_string(), "ab".to_string())
            ]
        );
        assert!(
            parse_query("status=success")
                .unwrap_err()
                .contains("doesn't model the `status`")
        );
        assert!(parse_query("page=1&page=2").unwrap_err().contains("twice"));
        assert!(parse_query("head_sha=%6").is_err());
    }
}
