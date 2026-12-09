//! An API answer, what to do about an error one, and percent-encoding for the paths cigen asks for.

use serde_json::Value;

/// An answer: its status, its text, and the headers an error message uses.
pub(super) struct Answer {
    pub status: u16,
    pub text: String,
    /// Where a redirect points
    pub location: Option<String>,
    /// `x-ratelimit-remaining`
    pub remaining: Option<u64>,
    /// `x-ratelimit-reset`, in seconds since the Unix epoch
    pub reset: Option<i64>,
}

/// What to do about an error answer.
pub(super) fn hint(answer: &Answer, token: bool) -> String {
    const SET_TOKEN: &str = "set `GH_TOKEN` (`GH_TOKEN=$(gh auth token)`)";
    if answer.remaining == Some(0) && matches!(answer.status, 403 | 429) {
        let reset = answer
            .reset
            .and_then(|reset| jiff::Timestamp::from_second(reset).ok())
            .map_or_else(String::new, |reset| format!(", until {reset}"));
        return if token {
            format!("the token's rate limit is spent{reset}")
        } else {
            format!(
                "the rate limit for requests without a token (60 an hour) is spent{reset}: {SET_TOKEN}"
            )
        };
    }
    match (answer.status, token) {
        (300..=399, _) => format!(
            "it redirects to `{}`, and cigen doesn't follow redirects: a repository that was renamed or \
             moved goes by its new `<owner>/<repo>`",
            answer.location.as_deref().unwrap_or("nowhere")
        ),
        (401, true) => format!("the token isn't valid: {SET_TOKEN}"),
        (401 | 403 | 404, false) => format!(
            "a private repository's runs need a token, and requests without one are limited to 60 an \
             hour: {SET_TOKEN}"
        ),
        (403 | 429, true) => {
            "the token can't read the repository's Actions, or its rate limit is spent".to_string()
        }
        (404, true) => "there's no such run, or the token can't see the repository".to_string(),
        _ => "GitHub's API failed".to_string(),
    }
}

/// The `message` of an API error's JSON, or nothing.
pub(super) fn api_message(text: &str) -> String {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|body| {
            body.get("message")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default()
}

/// A path's segments percent-encoded, its slashes kept.
pub(super) fn encode_path(path: &str) -> String {
    path.split('/').map(encode).collect::<Vec<_>>().join("/")
}

/// Every byte but RFC 3986's unreserved ones percent-encoded.
pub(super) fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflow_paths_are_percent_encoded() {
        assert_eq!(
            encode_path(".github/workflows/a b#?.yml"),
            ".github/workflows/a%20b%23%3F.yml"
        );
    }
}
