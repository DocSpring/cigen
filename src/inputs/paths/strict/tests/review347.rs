//! #347: nested text through the same parser, programs a wrapper or an unknown program runs,
//! git's options after its subcommand, the writer spellings, a written name anywhere in a word,
//! build tools after a write, and inline programs read positively; and what stays read.

use super::{moves, refused};

fn refused_because(text: &str, why: &str) {
    let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
    assert!(got.contains(why), "{text}: {got}");
}

fn read(text: &str) {
    assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
}

const CONFIG: &str = "in a directory that configures a program";
const WROTE: &str = "a command after a copy, link, move, download or extracted archive";
const RUNS: &str = "an inline program, which may run a script";

#[test]
fn nested_text_gets_the_steps_rules() {
    for text in [
        ": $(\\cp a .git/hooks/x)",
        ": $(c\"p\" a .git/hooks/x)",
        ": $(</dev/null cp a .git/hooks/x)",
        "sh -c 'builtin command cp a .git/hooks/x'",
        "for f in $(cp a .git/hooks/x); do :; done",
        "case \"$(cp a .git/hooks/x)\" in *) :;; esac",
    ] {
        assert!(refused(text).is_some(), "{text}: {:?}", moves(text));
    }
    refused_because(
        ": $(function f { :; }; f)",
        "a function written with `function`",
    );
    read("V=$(git describe --tags)\nmake");
    read("for f in a b; do echo $f; done");
}

#[test]
fn a_program_an_unknown_program_names_is_checked_as_run() {
    for (text, why) in [
        ("flock lock.log cp a .git/hooks/x", CONFIG),
        ("taskset -c 0 cp a b\nmake", WROTE),
        ("chrt -o 0 git config core.hooksPath h", "a git setting"),
        ("flock lock.log -c 'cp a .git/hooks/x'", CONFIG),
        ("script -qec 'cp a .git/hooks/x' /dev/null", CONFIG),
        ("xvfb-run --command='cp a .git/hooks/x'", CONFIG),
        ("bundle exec cp a .git/hooks/x", CONFIG),
        ("flock lock.log python3 -c 'import os'", RUNS),
        ("psql -c '\\! sh tools/x.sh'", "a database client"),
        ("mysql -e 'system sh tools/x.sh'", "a database client"),
    ] {
        refused_because(text, why);
    }
    for text in [
        "make install\nmake",
        "sudo apt-get install -y git\nmake",
        "npm link\nmake",
        "pip install cp\nmake",
        "psql -c 'select 1'\nmake",
        "echo cp a .git/hooks/x",
        "python3 tools/run.py -c x\nmake",
    ] {
        read(text);
    }
}

#[test]
fn git_options_after_the_subcommand_are_checked() {
    for text in [
        "git clone -c core.hooksPath=h . cl",
        "git clone --config core.hooksPath=h . cl",
        "git clone --config=alias.x=!sh . cl",
        "git clone --template=t . cl",
        "git init --template t",
        "git clone -u 'sh x' . cl",
        "git fetch --upload-pack='sh x' .",
        "git clone -qc core.hooksPath=h . cl",
    ] {
        assert!(refused(text).is_some(), "{text}: {:?}", moves(text));
    }
    read("git clone -c user.name=x --depth 1 . cl");
    read("git switch -c branch");
}

#[test]
fn every_spelling_of_a_writer_counts() {
    for text in [
        "gzip -dk a.gz\nmake",
        "xz -d a.xz\nmake",
        "bsdtar xf a.tar\nmake",
        "split -l 1 a\nmake",
        "python3 -m zipfile -e a.zip .\nmake",
    ] {
        refused_because(text, WROTE);
    }
    // `cpio -i` may write its members anywhere, so it's refused for that first (STATUS 59).
    refused_because("cpio -i < a.cpio\nmake", "a write outside the project");
    // A write to the build file `make` reads runs it (#659).
    for text in [
        "shuf a -o Makefile\nmake",
        "link a Makefile\nmake",
        "iconv -f a -t b -o Makefile a\nmake",
        "find . -fprintf Makefile x\nmake",
        "openssl enc -in a -out Makefile\nmake",
    ] {
        refused_because(text, "a file the step wrote, run or read");
    }
    read("gzip -dc a.gz > a.txt\ncargo build");
    read("xz -l a.xz\nmake");
}

#[test]
fn a_written_name_counts_anywhere_and_build_tools_follow_no_write() {
    refused_because(
        "echo x > rules.txt\nmake -frules.txt",
        "a file the step wrote",
    );
    refused_because(
        "echo x > build.log\ncargo --config=build.log build",
        "a file the step wrote",
    );
    refused_because("echo x > rules.txt\nmake all", "a build tool after a write");
    refused_because(
        "echo x > rules.txt\nflock l make all",
        "a build tool after a write",
    );
    read("echo x > rules.txt\ncargo build");
    read("make all 2>&1 | tee build.log");
}

#[test]
fn inline_programs_are_read_positively() {
    for text in [
        "python3 -c \"import os; os.system('sh x')\"",
        "awk 'BEGIN { system(\"sh x\") }'",
        "awk '{ print | \"sh\" }'",
        "sed 's/a/b/e' f",
        "sed -n 'w out' f",
        "perl -e 'print 1'",
        "node -p \"require('./x')\"",
    ] {
        refused_because(text, RUNS);
    }
    for text in [
        "sed -n 's/^v//p' VERSION\nmake",
        "awk 'NR == 1' a.txt\nmake",
        "python3 -c 'print(1)'\nmake",
        "ruby -e 'print RUBY_ENGINE, \"-\", RUBY_VERSION'\nmake",
        "node -p '1 + 1'\nmake",
    ] {
        read(text);
    }
    refused_because("sed -i s/a/b/ f\nmake", "a command after an inline program");
    // Refused before the inline reading, by the rule on values cigen can't see.
    assert!(refused("ruby -e 'puts `x`'").is_some());
}
