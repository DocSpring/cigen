//! What a file, or a step's own text, does that may reach files the search can't name (#570):
//! a runner's own way of loading more files by a pattern, a script's own directory in a
//! spelling `own_dirs.rs` doesn't put in, a file sourced by a computed path, or a run of every
//! workspace's scripts. The search fails closed at each: the step counts as one that may write
//! an environment file, so the job's later steps always run.

use super::super::own_dirs::{makefile, ruby};
use regex::Regex;
use std::sync::LazyLock;

/// make's `include`, `-include` and `sinclude`, with what follows.
static MAKE_INCLUDE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^[ \t]*(?:-|s)?include[ \t]+(.*)$").expect("a valid regex"));

/// just's `mod NAME` and `mod? NAME`, which loads `NAME.just`, `NAME/justfile` and the like.
static JUST_MOD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^[ \t]*mod\??[ \t]+[A-Za-z_]").expect("a valid regex"));

/// A line naming a script's own path (`$0`, `${0…}`, `BASH_SOURCE`).
static OWN_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^.*(?:\$0(?-u:\b)|\$\{0|BASH_SOURCE).*$").expect("a valid regex")
});

/// `.` or `source` of a path with an expansion or a command (`. "${D}/env"`, `` . `pwd`/env ``),
/// whatever its extension.
static SOURCED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)(?:^|[;&|( \t])(?:\.|source)[ \t]+["']?([^ \t\n;&|]*[$`][^ \t\n;&|]*)"#)
        .expect("a valid regex")
});

/// A monorepo runner that runs a script in every workspace: `turbo`, `nx` or `lerna` as a whole
/// word followed by another, whatever comes before (`turbo build`, `env CI=1 nx build a`,
/// `xargs nx build`). Prose such as "echo turbo mode" counts too.
static WORKSPACES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)(?:^|[^A-Za-z0-9_-])(?:turbo|nx|lerna)[ \t]+[^ \t\n]").expect("a valid regex")
});

/// The script running itself (`sh "$0" path`, `"$0" sub`, `exec "$0"`): that leads only to a
/// file the search already reads.
static SELF_RUN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?:(?:^|[;&|( \t])(?:sh|bash|dash|zsh|exec)[ \t]+|(?:^|[;&|(])[ \t]*)"#,
        r#"(?:"\$0"|\$0)(?:[ \t);&|]|$)"#,
    ))
    .expect("a valid regex")
});

/// Whether a line naming the script's own path only runs the script again (`SELF_RUN`), or
/// only prints a message: a comment, or an `echo` or `printf` (to `>&2` or not) with nothing
/// else on the line that runs or expands a command.
fn message_line(line: &str) -> bool {
    let rest = SELF_RUN.replace_all(line, " ");
    if !["$0", "${0", "BASH_SOURCE"]
        .iter()
        .any(|own| rest.contains(own))
    {
        return true;
    }
    let line = line.replace(">&2", "");
    let line = line.trim_start();
    line.starts_with('#')
        || ((line.starts_with("echo ") || line.starts_with("printf "))
            && !["$(", "`", ";", "&", "|", "<(", ">("]
                .iter()
                .any(|runs| line.contains(runs)))
}

/// What `text` (from `file`, `None` for a step's own text, after `own_dirs_replaced`) does that
/// may reach a file the search can't name, as the error says it.
pub(in super::super) fn reach(file: Option<&str>, text: &str) -> Option<&'static str> {
    let file = file.unwrap_or_default();
    let name = file.rsplit('/').next().unwrap_or(file);
    // Each pattern runs only where its word is in the text: a large binary's readings are
    // searched whole (`tests/env_file_bytes.rs`).
    if makefile(file)
        && text.contains("include")
        && (MAKE_INCLUDE.captures_iter(text)).any(|found| found[1].contains(['*', '?', '[', '$']))
    {
        return Some("includes makefiles by a pattern or a variable");
    }
    if makefile(file)
        && (text.contains("shell") || text.contains("file") || text.contains("!="))
        && super::make_shell::runs_shell_value(file, text)
    {
        return Some("runs a value make takes from a command or a file");
    }
    let just = matches!(name, "justfile" | "Justfile" | ".justfile") || name.ends_with(".just");
    if just && text.contains("mod") && JUST_MOD.is_match(text) {
        return Some("loads a just module");
    }
    if ruby(file)
        && text.lines().any(|line| {
            ["Dir[", "Dir.glob", "FileList[", "Dir.each_child"]
                .iter()
                .any(|glob| line.contains(glob))
                && ["load", "require", "import"]
                    .iter()
                    .any(|loads| line.contains(loads))
        })
    {
        return Some("loads Ruby files by a pattern");
    }
    let own_path = ["$0", "${0", "BASH_SOURCE"]
        .iter()
        .any(|own| text.contains(own));
    if !file.is_empty()
        && own_path
        && OWN_PATH
            .find_iter(text)
            .any(|line| !message_line(line.as_str()))
    {
        return Some("finds files from its own path in a way cigen doesn't follow");
    }
    let outside = |path: &str| {
        let path = path.trim_start_matches(['"', '\'']);
        ["$HOME/", "${HOME}/"]
            .iter()
            .any(|home| path.starts_with(home))
    };
    let sources = text.contains(". ") || text.contains("source");
    if !file.is_empty() && sources && SOURCED.captures_iter(text).any(|found| !outside(&found[1])) {
        return Some("sources a file by a path cigen can't see");
    }
    if !file.is_empty() && super::computed_runs::runs_computed(file, text) {
        return Some(
            "runs content cigen can't see (a pipe into a shell, computed stdin, `eval` or a substitution)",
        );
    }
    let workspaces = ["turbo", "nx", "lerna"]
        .iter()
        .any(|runner| text.contains(runner));
    if workspaces && WORKSPACES.is_match(text) {
        return Some("runs a script in every workspace");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::reach;

    #[test]
    fn each_unseen_reach_is_found() {
        for (file, text) in [
            ("Makefile", "include $(wildcard mk/*.mk)\n"),
            ("Makefile", "-include mk/*.mk\n"),
            ("a.mk", "sinclude $(EXTRA)\n"),
            ("justfile", "mod ci\n"),
            ("ci.just", "mod? deploy\n"),
            ("Rakefile", "Dir['tasks/*.rb'].each { |f| load f }\n"),
            (
                "lib/tasks/a.rake",
                "Dir.glob('x/*.rb').each { |f| require f }\n",
            ),
            ("tools/a.sh", "sh \"$(dirname -- \"$0\")/b.sh\"\n"),
            (
                "tools/a.sh",
                "sh \"$(dirname \"$(readlink -f \"$0\")\")/b.sh\"\n",
            ),
            ("tools/a.sh", "here=$(realpath \"${BASH_SOURCE[0]}\")\n"),
            ("tools/a.sh", ". \"${D}/env\"\n"),
            ("tools/a.sh", "set -e; source $DIR/lib\n"),
            ("tools/a.sh", "turbo run setup\n"),
            ("tools/a.sh", "./node_modules/.bin/nx run-many -t setup\n"),
        ] {
            assert!(reach(Some(file), text).is_some(), "{file}: {text}");
        }
        assert!(reach(None, "lerna run setup").is_some());
        for first in [
            "turbo build",
            "npx nx build app",
            "pnpm exec turbo setup",
            "x && nx setup",
        ] {
            assert!(reach(None, first).is_some(), "{first}");
        }
        assert!(reach(Some("package.json"), "\"setup\": \"turbo build\"").is_some());
        for text in [
            "env CI=1 nx build a",
            "sudo turbo build",
            "time lerna exec x",
            "xargs nx build",
            "echo turbo mode",
        ] {
            assert!(reach(None, text).is_some(), "{text}");
        }
        for (file, text) in [
            ("tools/a.sh", "me=\"$0\"\n"),
            ("tools/a.sh", "sh \"${0:A:h}/b.sh\"\n"),
            ("tools/a.sh", "x=${BASH_SOURCE[0]}\n"),
            ("tools/a.sh", "echo \"$0\"; sh \"${0%/*}/b\"\n"),
            ("tools/a.sh", ". \"`pwd`/env\"\n"),
            ("tools/a.sh", "source `git rev-parse --show-toplevel`/env\n"),
        ] {
            assert!(reach(Some(file), text).is_some(), "{file}: {text}");
        }
        for (file, text) in [
            ("Makefile", "include common.mk\n"),
            ("tools/a.sh", "echo \"usage: $0 <dir>\"\n"),
            ("tools/a.sh", "printf '%s: bad\\n' \"$0\" >&2\n"),
            ("tools/a.sh", "# Run as: $0\n"),
            (
                "tools/a.sh",
                "PATH=\"$(sh \"$0\" path shellcheck):$PATH\"\n",
            ),
            ("tools/a.sh", "exec \"$0\" again\n"),
            ("tools/a.sh", ". \"$HOME/.cargo/env\"\n"),
            ("tools/a.sh", ". tools/env\n"),
            ("justfile", "build:\n    cargo build\n"),
            ("Rakefile", "files = Dir['app/**/*.rb']\n"),
        ] {
            assert!(reach(Some(file), text).is_none(), "{file}: {text}");
        }
    }
}
