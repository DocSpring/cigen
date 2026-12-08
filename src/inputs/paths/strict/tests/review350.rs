//! #350's harmless forms (B of #347's design): a backslash in double quotes, brace expansion of
//! literal alternatives, quoted patterns as an option's value and a glob among `tar`'s files.

use super::{moves, refused};

fn refused_because(text: &str, why: &str) {
    let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
    assert!(got.contains(why), "{text}: {got}");
}

fn read(text: &str) {
    assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
}

const BRACE: &str = "a brace expansion";
const UNSEEN: &str = "a value cigen can't see";

#[test]
fn mastodons_archive_step_is_read() {
    read("tar --exclude={\"*.br\",\"*.gz\"} -zcf artifacts.tar.gz public/assets public/packs*");
    read("tar --exclude='*.br' --exclude='*.gz' -zcf artifacts.tar.gz public/assets");
    read("tar --exclude '*.map' -czf dist.tgz dist");
    read("tar -tzf artifacts.tar.gz public/packs*");
    read("rsync -a --exclude='*.tmp' --include='*.rb' src/ dst/");
    read("grep -r --include='*.rb' --exclude-dir='vendor*' TODO app");
    read("find spec -name '*_spec.rb' -o -path 'test/*'");
}

#[test]
fn a_glob_among_tars_files_only_where_it_names_project_paths() {
    // A glob that may match a file named like an option (`--to-command=…`), or the archive.
    for text in [
        "tar -czf out.tgz *",
        "tar -czf out.tgz -- -*",
        "tar -czf out*.tgz src",
        "tar czf out*.tgz src",
        "tar -czf out.tgz -C dir* src",
        "tar -czf out.tgz ../shared*",
        "tar -czf out.tgz /etc/*",
        // An unquoted pattern is matched against file names before tar sees it.
        "tar --exclude=*.br -czf out.tgz src",
        // Only the pattern options of the program.
        "tar --to-command='*.sh' -xf a.tar",
        "cat --exclude='*.sh'",
        "sh tools/run*.sh",
    ] {
        refused_because(text, UNSEEN);
    }
}

#[test]
fn literal_alternatives_in_braces_are_words() {
    read("echo {a,b} x{c,d}y {'*.br',\"*.gz\"} {,e}");
    read("mkdir -p tmp/{cache,pids,sockets}");
    // The paths a step names come from tokens that keep braces, so a word made by one is a value
    // cigen can't see wherever it may name a script: in a command that runs one, or a copy.
    refused_because("sh tools/{a,b}.sh", UNSEEN);
    refused_because("cp tools/{pre-commit,pre-push} .git/hooks/", UNSEEN);
    refused_because("bundle exec rspec spec/{a,b}_spec.rb", UNSEEN);
    // Among tar's files it names paths tar only archives.
    read("tar -czf out.tgz public/{assets,packs}");
    refused_because("{sh,tools/a.sh}", "a command word cigen can't read");
}

#[test]
fn any_other_brace_is_refused() {
    for text in [
        "echo {a}",
        "echo {1..3}",
        "echo {a..z}",
        "echo {a,{b,c}}",
        "echo {a,b}{c,d}",
        "echo {a,$X}",
        "echo $X{a,b}",
        "echo {a,`x`}",
        "echo {a,\"$X\"}",
        "echo {a,\\b}",
        "echo {a,b",
        "X={a,b} make",
        "echo x > {a,b}",
    ] {
        refused_because(text, BRACE);
    }
}
