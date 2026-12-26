//! The project files a filter driver runs (STATUS known problem 54). A driver's `clean`,
//! `smudge` and `process` commands decide the bytes a checkout writes, so when one runs a
//! script in the repository (`sh tools/smudge.sh`), that script is hashed with the driver's
//! config, and so is every file it leads to in turn.
//!
//! Git runs a driver's command through the shell, and a skip must never depend on parsing shell
//! fully. So the command, and each tracked script it leads to, is read only when every line is
//! blank, a comment, or plain words of [`plain`] characters: no expansion, quote, operator,
//! redirection or glob. Each word that names a tracked file (from the top level, where git runs
//! the driver) is hashed and read the same way. A word with a `/` that names no tracked file
//! came from outside the commit. Either of those, or text outside the grammar, makes the driver
//! unreadable, and the files it filters hash as a value used once, so the job runs. A bare word
//! that names no tracked file (`git-lfs`, `cat`) is a program on `PATH` or an argument, as
//! before.

use std::collections::BTreeSet;
use std::path::Path;

/// More files than this behind one driver and cigen stops following them: the driver is
/// unreadable.
const MAX_FILES: usize = 32;

/// Whether `c` may stand in a word the grammar reads: letters, digits and `_ . / % = + : , @ -`.
/// `%f`, the path git fills in, is one.
fn plain(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_./%=+:,@-".contains(c)
}

/// The text the hash takes for the files `commands` (a driver's `clean`, `smudge` and `process`)
/// lead to from `top`, each with its content's digest, in order: empty when they run no project
/// file. An error says why the driver is unreadable.
pub(super) fn driven_files(top: &Path, commands: &[&str]) -> Result<String, String> {
    let mut seen = BTreeSet::new();
    let mut pending: Vec<String> = Vec::new();
    for command in commands {
        pending.extend(words(command, "the driver's command")?);
    }
    let mut text = String::new();
    while let Some(word) = pending.pop() {
        let Some(path) = tracked(top, &word)? else {
            continue;
        };
        if !seen.insert(path.clone()) {
            continue;
        }
        if seen.len() > MAX_FILES {
            return Err(format!("it leads to more than {MAX_FILES} files"));
        }
        let bytes = content(top, &path)?;
        let digest = hex(&bytes);
        text.push_str(&format!("{path}={digest}\0"));
        let script = String::from_utf8(bytes)
            .map_err(|_| format!("`{path}`, a file it runs, isn't text cigen can read"))?;
        pending.extend(words(&script, &format!("`{path}`"))?);
    }
    Ok(text)
}

/// Whether `word` is a long option that runs a command from another directory.
fn changes_directory(word: &str) -> bool {
    ["--git-dir", "--work-tree", "--directory", "--chdir"]
        .iter()
        .any(|option| word == *option || word.starts_with(&format!("{option}=")))
}

/// The digest of the tracked file `path` from `top`, read as data and not followed (Git LFS's
/// `.lfsconfig`), or None when git doesn't track it.
pub(super) fn data_file(top: &Path, path: &str) -> Result<Option<String>, String> {
    match tracked(top, path)? {
        Some(path) => Ok(Some(hex(&content(top, &path)?))),
        None => Ok(None),
    }
}

fn hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The words of `text`, when every line is blank, a comment or plain words.
fn words(text: &str, what: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(c) = line
            .chars()
            .find(|c| !plain(*c) && !c.is_ascii_whitespace())
        {
            return Err(format!(
                "{what} holds `{c}`, which cigen doesn't read in a filter driver: `{line}`"
            ));
        }
        let mut line_words: Vec<&str> = line.split_ascii_whitespace().collect();
        // `env` sets variables (`env PATH=tools mytool`) and changes directory (`env -C`).
        if line_words.contains(&"env") {
            return Err(format!(
                "{what} runs `env`, which can change what a command runs: `{line}`"
            ));
        }
        // `exec mytool` and `command mytool` run `mytool`: read the words after them.
        while line_words
            .first()
            .is_some_and(|word| matches!(*word, "exec" | "command"))
        {
            line_words.remove(0);
        }
        // An option that changes directory makes every later relative path name another file;
        // an option holding a path (`--config=tools/c.yml`, `-ftools/c.yml`) names a file
        // cigen would otherwise not see.
        if let Some(word) = line_words.iter().find(|word| {
            word.starts_with('-')
                && (word.contains('/') || word.starts_with("-C") || changes_directory(word))
        }) {
            return Err(format!(
                "{what} passes `{word}`, an option that names a path or changes directory: `{line}`"
            ));
        }
        // An assignment before the command (`PATH=tools mytool`, `GIT_DIR=x git`) changes what
        // it runs or reads; after it (`--opt=value`) it's an argument.
        if let Some(word) = line_words.first().filter(|word| word.contains('=')) {
            return Err(format!(
                "{what} sets `{word}` before a command, which can change what it runs: `{line}`"
            ));
        }
        // A move makes every later relative path name another file.
        if let Some(word @ ("cd" | "pushd" | "popd")) = line_words.first().copied() {
            return Err(format!(
                "{what} changes directory (`{word}`), so cigen can't tell which files its paths name: `{line}`"
            ));
        }
        words.extend(
            line_words
                .into_iter()
                .filter(|word| !word.starts_with('-'))
                .map(str::to_string),
        );
    }
    Ok(words)
}

/// The path from `top` of the tracked file `word` names, if it names one. A word with a `/`
/// that names none is an error: a file from outside the commit.
fn tracked(top: &Path, word: &str) -> Result<Option<String>, String> {
    let outside = || {
        Err(format!(
            "`{word}`, a path it names, isn't a file git tracks, so CI has it only from outside the commit"
        ))
    };
    let path_like = word.contains('/');
    let Some(path) = normal(word) else {
        return if path_like { outside() } else { Ok(None) };
    };
    let output = crate::git::command(top)
        .args(["ls-files", "-z", "--", &format!(":(literal){path}")])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| format!("running git ls-files: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let listed = output
        .stdout
        .split(|byte| *byte == 0)
        .any(|name| name == path.as_bytes());
    match (listed, path_like) {
        (true, _) => Ok(Some(path)),
        (false, true) => outside(),
        (false, false) => Ok(None),
    }
}

/// `word` as a path from the top level, without `.` parts, or None when it leaves the work tree
/// or is absolute.
fn normal(word: &str) -> Option<String> {
    if word.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in word.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The bytes of the tracked file `path`: from the disk, or the index's blob when a sparse
/// checkout left it out.
fn content(top: &Path, path: &str) -> Result<Vec<u8>, String> {
    if let Ok(bytes) = std::fs::read(top.join(path)) {
        return Ok(bytes);
    }
    let output = crate::git::command(top)
        .args(["cat-file", "blob", &format!(":{path}")])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| format!("running git cat-file: {error}"))?;
    if !output.status.success() {
        return Err(format!("cigen can't read `{path}`, a file it runs"));
    }
    Ok(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grammar_refuses_anything_but_plain_words() {
        assert!(words("git-lfs smudge -- %f", "c").is_ok());
        assert!(words("#!/bin/sh\n\ncat\n", "c").is_ok());
        assert!(words("mytool --opt=value a=b", "c").is_ok());
        assert_eq!(
            words("exec command sh tools/x.sh", "c").unwrap(),
            ["sh", "tools/x.sh"]
        );
        for refused in [
            "sh $DIR/x.sh",
            "sh `x`",
            "a | b",
            "a; b",
            "a && b",
            "a > f",
            "a < f",
            "sh 'x.sh'",
            "sh \"x.sh\"",
            "sh x*.sh",
            "sh x?.sh",
            "(a)",
            "{ a; }",
            "a\\\nb",
            "sh ~/x.sh",
            "PATH=tools mytool",
            "GIT_DIR=x git cat-file",
            "A=1 B=2 sh x.sh",
            "cd tools",
            "pushd tools",
            "popd",
            "mytool --config=tools/conf.yml",
            "mytool -ftools/conf.yml",
            "env PATH=tools mytool",
            "exec env GIT_DIR=x git cat-file",
            "exec PATH=tools mytool",
            "command cd tools",
            "git -C tools cat-file",
            "make -Ctools",
            "git --git-dir=x cat-file",
            "git --work-tree x cat-file",
            "tar --directory=x",
            "mytool --chdir=x",
        ] {
            assert!(words(refused, "c").is_err(), "{refused}");
        }
    }

    #[test]
    fn a_path_is_read_from_the_top_level() {
        assert_eq!(normal("./tools/x.sh").as_deref(), Some("tools/x.sh"));
        assert_eq!(normal("tools/../x.sh").as_deref(), Some("x.sh"));
        assert_eq!(normal("../x.sh"), None);
        assert_eq!(normal("/usr/bin/x"), None);
    }
}
