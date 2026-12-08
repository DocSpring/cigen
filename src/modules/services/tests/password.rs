//! #446: a Postgres password with symbols is percent-encoded in `DATABASE_URL` and set as is in
//! `PGPASSWORD`, through the shell lines each provider writes. Each line is run by a real shell
//! here, so the value a job sees is checked, not the text.
use super::*;
use std::process::Command;

const PASSWORDS: &[&str] = &["Ab-12cd<34", "p@ss w'rd\"$x`y\\z", "100%;&|>!*?#~"];

fn params(password: &str) -> String {
    let quoted = serde_json::to_string(password).unwrap();
    format!("{{postgres: {{ version: \"17\", env: {{ POSTGRES_PASSWORD: {quoted} }} }}}}")
}

/// The lines of `script` that set the job's variables, run by `sh` with `GITHUB_ENV` in a
/// temporary file: the file's text.
fn github_env(script: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("env");
    let lines: String = (script.lines())
        .filter(|line| line.starts_with("echo"))
        .map(|line| format!("{line}\n"))
        .collect();
    let status = Command::new("sh")
        .arg("-c")
        .arg(format!("host=db; port=5432\n{lines}"))
        .env("GITHUB_ENV", &file)
        .status()
        .unwrap();
    assert!(status.success(), "{lines}");
    std::fs::read_to_string(file).unwrap()
}

/// The lines of `script` that write `$BASH_ENV`, run by `sh`, then the file sourced by bash, as
/// CircleCI does: `PGPASSWORD` and `DATABASE_URL` as bash sees them.
fn circleci_env(script: &str) -> (String, String) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bash_env");
    let lines: String = (script.lines())
        .filter(|line| line.starts_with("echo 'export"))
        .map(|line| format!("{line}\n"))
        .collect();
    let status = Command::new("sh")
        .arg("-c")
        .arg(&lines)
        .env("BASH_ENV", &file)
        .status()
        .unwrap();
    assert!(status.success(), "{lines}");
    let output = Command::new("bash")
        .arg("-c")
        .arg(". \"$1\"; printf '%s\\n%s' \"$PGPASSWORD\" \"$DATABASE_URL\"")
        .arg("bash")
        .arg(&file)
        .env_remove("BASH_ENV")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let (password, url) = text.split_once('\n').unwrap();
    (password.to_string(), url.to_string())
}

#[test]
fn a_password_with_symbols_is_encoded_in_the_url_and_kept_in_pgpassword() {
    for password in PASSWORDS {
        let encoded = super::super::kinds::percent_encoded(password);
        let module = services(&params(password), "cimg/base:current").unwrap();
        let github = module.expand("github").unwrap();
        assert_eq!(
            github.services["postgres"].environment["POSTGRES_PASSWORD"],
            *password
        );
        let env = github_env(script(&github.before[0]));
        assert!(
            env.lines()
                .any(|line| line == format!("PGPASSWORD={password}")),
            "{password}\n{env}"
        );
        assert!(
            env.lines().any(|line| line
                == format!("DATABASE_URL=postgres://postgres:{encoded}@db:5432/postgres")),
            "{password}\n{env}"
        );
        let circleci = module.expand("circleci").unwrap();
        let (pgpassword, url) = circleci_env(script(&circleci.before[0]));
        assert_eq!(pgpassword, *password);
        assert_eq!(
            url,
            format!("postgres://postgres:{encoded}@127.0.0.1:5432/postgres")
        );
    }
}

#[test]
fn percent_encoding_keeps_only_unreserved_characters() {
    let encode = super::super::kinds::percent_encoded;
    assert_eq!(encode("Ab-12cd<34"), "Ab-12cd%3C34");
    assert_eq!(encode("a.b_c~d"), "a.b_c~d");
    assert_eq!(encode("p@ss:/ %"), "p%40ss%3A%2F%20%25");
    assert_eq!(encode("é"), "%C3%A9");
}
