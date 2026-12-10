//! #446: a Postgres password with symbols is percent-encoded in `DATABASE_URL` and set as is in
//! `PGPASSWORD`, through the shell lines each provider writes. Each line is run by a real shell
//! here, so the value a job sees is checked, not the text.
use super::*;

/// Real shells: `sh` and `bash` aren't there on Windows (its `bash` is the WSL stub).
#[cfg(unix)]
mod shells {
    use super::*;
    use std::process::Command;

    /// Backslashes in each form dash's `echo` would expand (`\n`, `\\`, `\c`, `\0101`), one that
    /// would add a line to `$GITHUB_ENV`, and the rest of the shell's and YAML's own characters.
    const PASSWORDS: &[&str] = &[
        "Ab-12cd<34",
        "p@ss w'rd\"$x`y\\z",
        "100%;&|>!*?#~",
        "a\\nb",
        "a\\\\b",
        "x\\cy",
        "oct\\0101",
        "tab\\there",
        "p\\nNODE_OPTIONS=--require=/tmp/x.js",
        "-n",
        "trailing\\",
    ];

    fn params(password: &str) -> String {
        let quoted = serde_json::to_string(password).unwrap();
        format!("{{postgres: {{ version: \"17\", env: {{ POSTGRES_PASSWORD: {quoted} }} }}}}")
    }

    /// The lines of `script` that write `variable`'s file, each starting with `start`, run by
    /// `shell` with the file in a temporary directory: the file's path, in that directory.
    fn written(
        shell: &str,
        script: &str,
        start: &str,
        variable: &str,
    ) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("env");
        let lines: String = (script.lines())
            .filter(|line| line.starts_with(start))
            .map(|line| format!("{line}\n"))
            .collect();
        let status = Command::new(shell)
            .arg("-c")
            .arg(format!("host=db; port=5432\n{lines}"))
            .env(variable, &file)
            .status()
            .unwrap();
        assert!(status.success(), "{shell}: {lines}");
        (dir, file)
    }

    /// The `$GITHUB_ENV` lines of `script`, run by `shell` (a container job's `sh`, which may be
    /// dash, or the runner's bash): the file's text.
    /// The whole script runs, as the step does: its `env` gives the first service's host and
    /// port, and `HOME` is the temporary directory too, for a client's config file.
    fn github_env(shell: &str, script: &str) -> String {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("env");
        let status = Command::new(shell)
            .arg("-c")
            .arg(script)
            .env("GITHUB_ENV", &file)
            .env("HOME", dir.path())
            .env("CIGEN_HOST_0", "db")
            .env("CIGEN_PORT_0", "5432")
            .status()
            .unwrap();
        assert!(status.success(), "{shell}: {script}");
        std::fs::read_to_string(file).unwrap()
    }

    /// The lines of `script` that write `$BASH_ENV`, run by bash as CircleCI does, then the file
    /// sourced by bash: `PGPASSWORD` and `DATABASE_URL` as bash sees them.
    fn circleci_env(script: &str) -> (String, String) {
        let (_dir, file) = written("bash", script, "printf '%s\\n' 'export", "BASH_ENV");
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
            let encoded = super::super::super::kinds::percent_encoded(password);
            let module = services(&params(password), "cimg/base:current").unwrap();
            let github = module.expand("github").unwrap();
            assert_eq!(
                github.services["postgres"].environment["POSTGRES_PASSWORD"],
                *password
            );
            for shell in ["sh", "bash"] {
                let env = github_env(shell, script(&github.before[0]));
                let lines: Vec<&str> = env.lines().collect();
                assert_eq!(
                    lines,
                    [
                        "PGHOST=db".to_string(),
                        "PGPORT=5432".to_string(),
                        "PGUSER=postgres".to_string(),
                        format!("PGPASSWORD={password}"),
                        "PGDATABASE=postgres".to_string(),
                        format!("DATABASE_URL=postgres://postgres:{encoded}@db:5432/postgres"),
                    ],
                    "{shell}: {password}"
                );
            }
            let circleci = module.expand("circleci").unwrap();
            let (pgpassword, url) = circleci_env(script(&circleci.before[0]));
            assert_eq!(pgpassword, *password);
            assert_eq!(
                url,
                format!("postgres://postgres:{encoded}@127.0.0.1:5432/postgres")
            );
        }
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
