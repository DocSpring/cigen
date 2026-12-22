//! #293's third review: every spelling of a write is read (a path, a wrapper, a combined
//! option, text a shell runs, an inline program), and what steps commonly write stays read.

use super::{moves, refused};

const WROTE: &str = "a command after a copy, link, move, download or extracted archive";
const INLINE: &str = "a command after an inline program";
const RUNS: &str = "an inline program, which may run a script";
/// A build tool reading the build file the step wrote (#659).
const BUILT: &str = "a file the step wrote, run or read";
const CONFIG: &str = "in a directory that configures a program";

#[test]
fn a_write_is_read_behind_any_spelling() {
    for (text, why) in [
        ("/bin/cp a b\nmake", WROTE),
        ("env LC_ALL=C cp a b\nmake", WROTE),
        (
            "sudo -u root install -m 755 a /usr/local/bin/a\nmake",
            "a write outside the project",
        ),
        ("timeout -k 1 30 rsync -a a/ b/\nmake", WROTE),
        ("nohup env /bin/cp a .git/hooks/pre-commit", CONFIG),
        ("sudo --user root cp a b\nmake", "a wrapper's option"),
        ("env -S 'cp a b'\nmake", "a wrapper's option"),
        ("sh -c 'cp a b'\nmake", WROTE),
        ("bash -ec 'if true; then env cp a b; fi'\nmake", WROTE),
        ("sh -c 'echo x > gen.sh'\nmake", "a write to a file"),
        ("sh -c 'cp a .cargo/config.toml'", CONFIG),
        ("sed -Ei s/a/b/ Makefile\nmake", BUILT),
        ("sed -Ei s/a/b/ notes.txt\nmake", INLINE),
        ("sed -n 'w gen.sh' in.txt\nmake", RUNS),
        // Refused where it writes, before the command after it (#610).
        (
            "awk 'BEGIN { print 1 > \"gen.sh\" }'\nmake",
            "an `awk` program that writes a file",
        ),
        ("perl -lne 'print' in.txt\nmake", RUNS),
        ("perl -Ilib -pi -e s/a/b/ Makefile\nmake", RUNS),
        ("ruby -e 'File.write(\"gen.sh\", 1)'\nmake", RUNS),
        ("python3 -c 'open(\"gen.sh\", \"w\")'\nmake", RUNS),
        ("python -Bc pass\nmake", RUNS),
        ("node -e 1\nmake", RUNS),
        ("node -r ./tools/x.js --eval 1\nmake", RUNS),
        ("php -r 1\nmake", RUNS),
        ("sort -o gen.sh in.txt\nmake", "a write to a file"),
        ("sort -uo gen.sh in.txt\nmake", "a write to a file"),
        ("sort --out=gen.sh in.txt\nmake", "a write to a file"),
        ("uniq in.txt Makefile\nmake", BUILT),
        ("env tee gen.sh < in.txt\nmake", "a write to a file"),
        (
            "printf x > out.log\necho \"$(sh out.log)\"",
            "a command substitution after a write",
        ),
        ("out=$(cp a b)\nmake", WROTE),
        ("X=$(env cp a b) make", "a "),
        ("echo \"$(sed -i s/a/b/ Makefile)\"\nmake", BUILT),
        ("echo \"$(sed -i s/a/b/ notes.txt)\"\nmake", INLINE),
        ("out=`tee gen.sh < in.txt`\nmake", "a write to a file"),
        ("out=$(printf x > gen.sh)\nmake", "a write to a file"),
        ("out=$(sh -c 'cp a b')\nmake", WROTE),
        (
            "out=$(echo $(python3 -c 'open(1)'))\nmake",
            "an inline program",
        ),
        ("out=$(python3 -c pass)\nmake", RUNS),
        ("out=$(cp a .git/hooks/pre-commit)", CONFIG),
        ("out=$(make gen >& gen.sh)\nmake", "a write to a file"),
        (
            "out=$(printf x > /dev/shm/gen.sh)\nmake",
            "a write outside the project",
        ),
        ("printf x > /dev/shm/gen.sh\nmake", "a "),
        // A download outside the project is refused where it stands (#564).
        (
            "curl -o /dev/shm/gen.sh https://example.com/x\nmake",
            "a download to a file outside the project",
        ),
        ("echo x > \"$(cp a b)\"\nmake", "a "),
    ] {
        let refusal = refused(text);
        assert!(
            refusal
                .as_deref()
                .is_some_and(|reason| reason.contains(why)),
            "{text}: {refusal:?}"
        );
    }
}

#[test]
fn a_git_option_before_the_subcommand_is_on_a_short_list() {
    for text in [
        "git --namespace x config core.hooksPath hooks",
        "git --git-dir=gd status",
        "git --git-dir gd status",
        "git --work-tree=. status",
        "git --exec-path=tools/bin hello",
        "git --config-env=core.hooksPath=HOOKS commit",
        "git --super-prefix=x status",
        "/usr/bin/git config core.hooksPath hooks",
        "env git -c alias.x=!sh commit",
        "GIT_COMMON_DIR=gd git status",
    ] {
        assert!(refused(text).is_some(), "{text}: {:?}", moves(text));
    }
}

#[test]
fn common_commands_are_still_read() {
    for text in [
        "git --no-pager log -1 --oneline\nmake",
        "git -P diff --stat\nmake",
        "git config --global --add safe.directory \"$GITHUB_WORKSPACE\"\nmake",
        "git config --global core.autocrlf false\nmake",
        "git config core.longpaths true\nmake",
        "sudo apt-get install -y jq\nmake",
        "sudo -E env PATH=/usr/bin apt-get install -y jq\nmake",
        "pnpm install --frozen-lockfile\nmake",
        "sh -c 'pnpm install'\nmake",
        "ruby -rbundler/setup tools/run.rb\nmake",
        "perl -Ilib tools/run.pl\nmake",
        "python3 -m pytest -c pytest.ini\nmake",
        "python3 tools/run.py -c x\nmake",
        "node tools/run.js -e\nmake",
        "sort names.txt | uniq -c\nmake",
        "sort -k 2 names.txt\nmake",
        "sleep 30 &\nmake 2>&1 | tee server.log",
        "sleep 30 &\necho started > run.log\ncargo build",
        "echo started > run.log\necho \"$(date)\"\ncargo build",
        "PERL5OPT=-Mstrict perl tools/run.pl",
        "V=$(cat VERSION)\nmake",
        "V=$(git describe --tags | cut -c2-)\nmake",
        "echo \"$(date)\"\nmake",
        "V=$(git describe --tags 2>/dev/null)\nmake",
        "V=$(make -s version 2>&1 >> /dev/null)\nmake",
        "V=$(make -s version >&2)\nmake",
        "make > /dev/stderr\nmake",
    ] {
        assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
    }
}
