//! A sourced script cigen can read in full (#904): only comments, blank lines and
//! `export NAME=literal`, as a file of version pins is. Such a file can't move the shell, define
//! a command or run one, so the step reads as if it weren't sourced, and the file is an input of
//! the job. Anything else, or anything odd, refuses it and the step hashes every file (#903): a
//! false skip is worse than a job that runs.

/// Variables a literal value still changes what a later command reads or runs through: the
/// shell's own (`PATH`, `CDPATH`, `BASH_ENV`), a program's or the loader's (`RUSTC_WRAPPER`,
/// `LD_*`), docker's and compose's (`DOCKER_BUILDKIT=0` reads another ignore file,
/// `COMPOSE_FILE` another file), and git's (`GIT_DIR`).
const REFUSED_PREFIXES: [&str; 6] = ["LD_", "DOCKER_", "BUILDKIT", "COMPOSE_", "GIT_", "BASH"];

/// Whether `text`, a sourced file's, is only comments, blank lines and `export NAME=literal`
/// lines whose names change nothing a command reads and whose values name no file:
/// `names_a_file` says whether a value's piece names a file or directory in the project.
pub(in crate::inputs::steps) fn accepted(text: &str, names_a_file: &dyn Fn(&str) -> bool) -> bool {
    // A carriage return is part of a value, or of a command's name, to the shell.
    !text.contains('\r')
        && text.lines().all(|line| {
            let line = line.trim_matches([' ', '\t']);
            line.is_empty() || line.starts_with('#') || export(line, names_a_file)
        })
}

/// Whether `line` is `export NAME=VALUE`, one assignment, with a name [`REFUSED_PREFIXES`] and
/// `variable_changes_commands` leave alone and a [`literal`] value.
fn export(line: &str, names_a_file: &dyn Fn(&str) -> bool) -> bool {
    let Some(assignment) = line.strip_prefix("export ") else {
        return false;
    };
    let Some((name, value)) = assignment.trim_start_matches(' ').split_once('=') else {
        return false;
    };
    plain_name(name)
        && !REFUSED_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
        && !crate::inputs::paths::variable_changes_commands(name)
        && literal(value).is_some_and(|value| {
            // A piece of the value that names a project file may be read by a program the
            // variable configures (`APP_CONFIG=app.yml`), as may one that is a flag, and `.` or
            // `..` names the whole project (`PYTHONPATH=.`) or what holds it.
            (value.split([' ', ':', ',', '=', '@', '+', ';']))
                .filter(|piece| !piece.is_empty())
                .all(|piece| {
                    !piece.starts_with('-') && !matches!(piece, "." | "..") && !names_a_file(piece)
                })
        })
}

/// A shell variable's name: letters, digits and `_`, not starting with a digit.
fn plain_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The text of `value` when it's a plain word, or one in single or double quotes, of letters,
/// digits and `_.:@+,%=-` (spaces too inside quotes): no `$`, backtick, `\`, `/`, `~`, glob,
/// or second quote, so the shell gives it as written and it names no path.
fn literal(value: &str) -> Option<&str> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_.:@+,%=-".contains(c);
    let quoted = (value.len() >= 2)
        .then(|| {
            ['"', '\'']
                .into_iter()
                .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote))
        })
        .flatten();
    match quoted {
        Some(inner) => inner.chars().all(|c| plain(c) || c == ' ').then_some(inner),
        None => value.chars().all(plain).then_some(value),
    }
}

#[cfg(test)]
mod tests {
    use super::accepted;

    fn read(text: &str) -> bool {
        accepted(text, &|piece| matches!(piece, "app.yml" | "deploy"))
    }

    #[test]
    fn comments_and_literal_exports_are_read() {
        for text in [
            "",
            "\n\n",
            "# versions\nexport NODE_VERSION=22.11.0\nexport APP_RELEASE=\"2026.12\"\n",
            "#!/usr/bin/env bash\n  export A=1\n\texport B='x y'\n",
            "export EMPTY=\nexport Q=\"\"\nexport S=''\n",
            "export IMAGE=ruby:3.3-slim\nexport LIST=a,b,c\n",
            "export   SPACED=1\n",
        ] {
            assert!(read(text), "{text:?}");
        }
    }

    #[test]
    fn any_other_line_refuses_the_file() {
        for text in [
            // The project, or what holds it.
            "export PYTHONPATH=.",
            "export A=a:.",
            "export CONF_DIR=..",
            // A variable that points a program at what it loads, even at a name the commit
            // doesn't hold yet (#592).
            "export CLASSPATH=build",
            "export GEM_HOME=gems",
            "export LUA_INIT=x",
            "export MAVEN_OPTS=x",
            // Moves.
            "cd deploy",
            "pushd deploy",
            "popd",
            // Another script, or text the shell runs.
            "source other.sh",
            ". ./other.sh",
            "eval x",
            // A function or an alias.
            "docker() { command docker build other; }",
            "alias docker=echo",
            "function f { :; }",
            // Any other command, or a form of export cigen doesn't read.
            "echo hi",
            "set -a",
            "A=1",
            "export A",
            "export A=1 B=2",
            "export -n A",
            "export -p",
            "declare -x A=1",
            "readonly A=1",
            "export A=1; cd deploy",
            "export A=1 # pinned",
            "export A=1\r",
            "export 1A=1",
            "export A-B=1",
            // Names that change what a command reads or runs.
            "export DOCKER_BUILDKIT=0",
            "export DOCKER_CONTEXT=x",
            "export BUILDKIT_PROGRESS=plain",
            "export COMPOSE_FILE=x",
            "export GIT_DIR=x",
            "export PATH=x",
            "export CDPATH=x",
            "export HOME=x",
            "export BASH_ENV=x",
            "export ENV=x",
            "export IFS=x",
            "export LD_PRELOAD=x",
            "export RUSTC_WRAPPER=x",
            "export MAKEFILES=x",
            // Values the shell doesn't give as written, or that name a path, a project file or
            // a flag.
            "export A=$B",
            "export A=\"$B\"",
            "export A=${B}",
            "export A=`id`",
            "export A=\"$(cat .tool-version)\"",
            "export A=a\\b",
            "export A='a\\b'",
            "export A=img/Dockerfile",
            "export A=~",
            "export A=*.yml",
            "export A=a?",
            "export A=[ab]",
            "export A={a,b}",
            "export A=\"a\"b",
            "export A='a'\"b\"",
            "export A=\"a",
            "export A=a b",
            "export A=app.yml",
            "export A=\"x app.yml\"",
            "export A=deploy",
            "export A=deploy:x",
            "export A=-x",
            "export A=\"--require x\"",
        ] {
            assert!(!read(text), "{text:?}");
            assert!(!read(&format!("export OK=1\n{text}\n")), "{text:?}");
        }
    }
}
