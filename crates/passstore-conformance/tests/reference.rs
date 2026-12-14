//! The conformance cases against the reference store, as VisualCI runs them against its own:
//! the binary, with a token command signing with a test key and a setup command calling the
//! reference store's admin endpoint. A store that breaks the protocol fails them.

use cigen_passstore::{Mode, PassStore};
use std::process::{Command, Output};

const KEY: &str = "conformance-test-key";

fn conformance(store: &PassStore) -> Output {
    let binary = env!("CARGO_BIN_EXE_cigen-store-conformance");
    Command::new(binary)
        .env("CIGEN_CONFORMANCE_URL", store.url())
        .env(
            "CIGEN_CONFORMANCE_TOKEN_CMD",
            format!("'{binary}' sign-token"),
        )
        .env(
            "CIGEN_CONFORMANCE_SETUP_CMD",
            format!("'{binary}' reference-setup"),
        )
        .env("CIGEN_CONFORMANCE_TEST_KEY", KEY)
        // Plain HTTP to this machine skips the proxy, as cigen's client does: with these, a request
        // that went through one would fail.
        .envs(DEAD_PROXIES.map(|name| (name, "http://127.0.0.1:9")))
        .output()
        .unwrap()
}

const DEAD_PROXIES: [&str; 6] = [
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
];

fn reference() -> PassStore {
    let store = PassStore::start().unwrap();
    store.accept_signed_tokens(KEY);
    store
}

#[test]
fn the_reference_store_passes_every_case() {
    let output = conformance(&reference());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let lines: Vec<&str> = stdout
        .lines()
        .filter(|line| line.starts_with("ok "))
        .collect();
    assert_eq!(
        lines.len(),
        cigen_passstore_conformance::cases::CASES.len(),
        "{stdout}"
    );
}

#[test]
fn a_store_that_breaks_the_protocol_fails() {
    for mode in [
        Mode::WrongKey,
        Mode::Garbage,
        Mode::Error,
        Mode::NotRecorded,
        Mode::OverQuota,
    ] {
        let store = reference();
        store.set_mode(mode);
        let output = conformance(&store);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(!output.status.success(), "{mode:?}: {stdout}");
        assert!(stdout.contains("FAIL "), "{mode:?}: {stdout}");
    }
}

#[test]
fn a_store_that_refuses_signed_tokens_fails_and_names_the_case() {
    // Without the key, the store refuses every token, and the setup command fails.
    let store = PassStore::start().unwrap();
    let output = conformance(&store);
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("FAIL  a pull request writes its own scope"),
        "{stdout}"
    );
    assert!(stdout.contains(" cases failed"), "{stdout}");
}

#[test]
fn the_reference_stores_setup_takes_its_key() {
    let store = reference();
    let setup = |key: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cigen-store-conformance"))
            .arg("reference-setup")
            .env("CIGEN_CONFORMANCE_URL", store.url())
            .env("CIGEN_CONFORMANCE_TEST_KEY", key)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let body =
            br#"{"repository_id": 9, "owner_id": 9, "default_branch": "main", "public": true}"#;
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), body).unwrap();
        child.wait_with_output().unwrap()
    };
    let refused = setup("another-key");
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("401"),
        "{refused:?}"
    );
    assert!(setup(KEY).status.success());
}
