//! Where the harness may send a token.

/// Whether `url` may carry a token, as cigen's client decides it (`may_carry_token` in
/// src/store/http.rs): HTTPS, or plain HTTP to this machine, with no user info.
pub fn may_carry_token(url: &str) -> bool {
    let Ok(uri) = url.parse::<ureq::http::Uri>() else {
        return false;
    };
    let Some(authority) = uri.authority() else {
        return false;
    };
    if authority.as_str().contains('@') {
        return false;
    }
    match uri.scheme_str() {
        Some("https") => true,
        Some("http") => matches!(
            authority.host(),
            "localhost" | "127.0.0.1" | "[::1]" | "::1"
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_goes_only_where_cigens_client_sends_one() {
        for fine in [
            "https://store.example",
            "http://localhost:8080",
            "http://127.0.0.1:1/x",
            "http://[::1]:2",
        ] {
            assert!(may_carry_token(fine), "{fine}");
        }
        for bad in [
            "http://store.example",
            "http://localhost@evil.example",
            "https://u:p@store.example",
            "ftp://x",
            "x",
        ] {
            assert!(!may_carry_token(bad), "{bad}");
        }
    }
}
