//! Settings a vouched step's unread text may write, which a later step reads without naming them:
//! `git config core.hooksPath tools/hooks` makes a later `git commit` run a project script, and
//! `npm config set script-shell …` changes what `npm test` runs. The grammar refuses such writes
//! when it reads them; in a vouched step cigen didn't read, the raw text decides, and any mention
//! keeps the refusal. False refusals are fine here: a false skip isn't.

use super::super::written::CONFIG_DIRECTORIES;

/// Directories of settings files beyond the grammar's [`CONFIG_DIRECTORIES`].
const MORE_DIRECTORIES: &[&str] = &[".docker", ".ssh", ".m2", ".gradle", ".pip", ".npm", ".yarn"];

/// Settings files, and words that name or set settings, matched anywhere in the text (lowercased).
const MENTIONS: &[&str] = &[
    "gitconfig",
    "hookspath",
    "git_config",
    ".npmrc",
    ".yarnrc",
    ".pnpmfile",
    "pip.conf",
    "pip.ini",
    ".pypirc",
    ".pydistutils.cfg",
    ".condarc",
    ".gemrc",
    ".netrc",
    ".curlrc",
    ".wgetrc",
    "go env -w",
];

/// Programs that write their own settings with a `config` (or `set`) subcommand.
const CONFIGURED: &[&str] = &[
    "git", "npm", "pnpm", "yarn", "bundle", "bundler", "pip", "pip3", "poetry", "gem", "composer",
    "conda", "pdm", "uv", "cargo", "docker", "dotnet", "nuget",
];

/// What in `text` may write settings a later step reads, quoted, if anything.
pub(in crate::inputs) fn writes_settings(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let spaced = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(found) = MENTIONS.iter().find(|mention| spaced.contains(*mention)) {
        return Some(format!("`{found}`"));
    }
    let words: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || "\"'`;&|()<>=".contains(c))
        .filter(|word| !word.is_empty())
        .collect();
    let directory = (CONFIG_DIRECTORIES.iter().chain(MORE_DIRECTORIES)).find(|dir| {
        words.iter().any(|word| {
            let word = word.trim_end_matches('/');
            word == **dir || word.ends_with(&format!("/{dir}")) || word.contains(&format!("{dir}/"))
        })
    });
    if let Some(dir) = directory {
        return Some(format!("`{dir}`"));
    }
    let program = CONFIGURED.iter().find(|program| words.contains(program))?;
    let subcommand = ["config", "set"].into_iter().find(|sub| {
        words
            .windows(2)
            .any(|pair| pair[1] == *sub && CONFIGURED.contains(&pair[0]))
    });
    match subcommand {
        Some(sub) => Some(format!("`{program} … {sub}`")),
        // `git -C dir config …`, `npm --global config …`: a program and `config` anywhere.
        None => words
            .contains(&"config")
            .then(|| format!("`{program} … config`")),
    }
}

#[cfg(test)]
mod tests {
    use super::writes_settings;

    #[test]
    fn settings_writes_are_found() {
        for text in [
            "git config core.hooksPath tools/hooks",
            "git config --global core.hooksPath \"$PWD/tools/hooks\"",
            "git -C sub config alias.x '!sh tools/x.sh'",
            "cp tools/pre-commit .git/hooks/",
            "ln -s ../../tools/hooks .git/hooks",
            "export GIT_CONFIG_GLOBAL=$PWD/tools/gitconfig",
            "printf '[core]\\n' >> ~/.gitconfig",
            "npm config set script-shell tools/sh",
            "npm set script-shell tools/sh",
            "pnpm config set x y",
            "yarn config set x y",
            "echo x >> ~/.npmrc",
            "echo x > .yarnrc.yml",
            "bundle config set path vendor",
            "echo x > .bundle/config",
            "cp tools/config.toml ~/.cargo/config.toml",
            "pip config set global.index-url x",
            "echo x > ~/.pip/pip.conf",
            "cp tools/docker.json ~/.docker/config.json",
            "echo 'Host *' >> ~/.ssh/config",
            "echo machine x >> ~/.netrc",
            "go env -w GOFLAGS=-toolexec=tools/x",
            "ln -s tools/husky .husky",
        ] {
            assert!(writes_settings(text).is_some(), "{text}");
        }
    }

    #[test]
    fn plain_text_writes_no_settings() {
        for text in [
            "for dir in /opt/*/gems; do ln -s \"$dir\" gems; done",
            "git clone https://github.com/owner/repo.git vendor/repo",
            "set -e; npm ci",
            "./configure && make",
            "cat .github/workflows/ci.yml",
        ] {
            assert_eq!(writes_settings(text), None, "{text}");
        }
    }
}
