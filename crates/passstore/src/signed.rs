//! Tokens signed with a test key, so a store under test can be handed tokens from outside the
//! process (`cigen-store-conformance sign-token`), as a real store is handed GitHub's. An HS256
//! JWT whose payload holds the claims cigen's protocol reads: `repository_id`,
//! `repository_owner_id`, `ref`, `event_name`, `sha`, `run_id`, `run_attempt` and `aud`. Only
//! the reference store accepts them, and only after `PassStore::accept_signed_tokens`.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cigen_mockci::OidcClaims;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;

/// The JWT for `claims` (a JSON object), signed with `key`.
pub fn sign(claims: &Value, key: &str) -> String {
    let header = URL_SAFE_NO_PAD.encode(json!({ "alg": "HS256", "typ": "JWT" }).to_string());
    let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
    let signed = format!("{header}.{payload}");
    let signature = URL_SAFE_NO_PAD.encode(mac(key, &signed).finalize().into_bytes());
    format!("{signed}.{signature}")
}

/// The claims and audience of `token` when `key` signed it with HS256, or None.
pub fn verify(token: &str, key: &str) -> Option<(OidcClaims, String)> {
    let (signed, signature) = token.rsplit_once('.')?;
    let (_, payload) = signed.split_once('.')?;
    let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
    mac(key, signed).verify_slice(&signature).ok()?;
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
    let text = |name: &str| claims[name].as_str().map(String::from);
    // GitHub's tokens carry numbers as strings (`"repository_id": "123"`); either is read.
    let number =
        |name: &str| (claims[name].as_u64()).or_else(|| claims[name].as_str()?.parse().ok());
    let git_ref = text("ref")?;
    let oidc = OidcClaims {
        repository: text("repository").unwrap_or_default(),
        repository_id: number("repository_id")?,
        repository_owner_id: number("repository_owner_id")?,
        event_name: text("event_name")?,
        sha: text("sha")?,
        job_workflow_ref: text("job_workflow_ref").unwrap_or_default(),
        run_id: number("run_id")
            .and_then(|id| i64::try_from(id).ok())
            .unwrap_or(1),
        run_attempt: number("run_attempt")
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(1),
        git_ref,
    };
    Some((oidc, text("aud")?))
}

fn mac(key: &str, text: &str) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).expect("HMAC takes any key");
    mac.update(text.as_bytes());
    mac
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims() -> Value {
        json!({
            "repository_id": "5", "repository_owner_id": 7, "ref": "refs/heads/main",
            "event_name": "push", "sha": "abc", "run_id": 3, "run_attempt": 1, "aud": "cigen",
        })
    }

    #[test]
    fn a_signed_token_verifies_with_its_key_only() {
        let token = sign(&claims(), "k1");
        let (oidc, audience) = verify(&token, "k1").unwrap();
        assert_eq!(
            (oidc.repository_id, oidc.git_ref.as_str()),
            (5, "refs/heads/main")
        );
        assert_eq!(audience, "cigen");
        assert!(verify(&token, "k2").is_none());
        // A payload changed after signing.
        let (header, rest) = token.split_once('.').unwrap();
        let (_, signature) = rest.split_once('.').unwrap();
        let mut forged = claims();
        forged["repository_id"] = json!(6);
        let payload = URL_SAFE_NO_PAD.encode(forged.to_string());
        assert!(verify(&format!("{header}.{payload}.{signature}"), "k1").is_none());
        // Unsigned.
        let none = URL_SAFE_NO_PAD.encode(json!({ "alg": "none" }).to_string());
        assert!(verify(&format!("{none}.{payload}."), "k1").is_none());
    }
}
