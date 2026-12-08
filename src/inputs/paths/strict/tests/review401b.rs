//! Round 2 of the review of #401: ssh's options after the host, a package manager's subcommands
//! matched exactly, git's abbreviated options that take a value, `ls-remote --exec`, scp's and
//! sftp's `-D`, and the variables that feed the new readers.

use super::{moves, refused};

fn refuses(texts: &[&str]) {
    for text in texts {
        assert!(
            refused(text).is_some(),
            "{text} was read: {:?}",
            moves(text)
        );
    }
}

fn reads(texts: &[&str]) {
    for text in texts {
        assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
    }
}

#[test]
fn ssh_reads_options_after_the_host() {
    refuses(&[
        "ssh -o BatchMode=yes h -o 'ProxyCommand=sh x.sh' true",
        "ssh h -o ProxyCommand=x true",
        "ssh h -F tools/sshcfg true",
        "ssh -S /tmp/c h -o ProxyCommand=x true",
        "ssh -oLocalCommand=x h",
        "ssh -o PermitLocalCommand=yes h",
        "ssh -I pkcs11.so h",
        "rsync -a -e 'ssh h -o ProxyCommand=x' src/ h:d",
        "scp -D ./tools/srv a h:/tmp/x",
        "sftp -D 'sh x.sh' -b /dev/null h",
        "sftp -b batch.txt h",
    ]);
    reads(&[
        "ssh -o StrictHostKeyChecking=no user@h uptime",
        "ssh user@h -o StrictHostKeyChecking=no -p 22 uptime",
        "ssh -i key -o BatchMode=yes h ls -la",
        "scp -o StrictHostKeyChecking=no -P 22 a h:b",
    ]);
}

#[test]
fn a_package_managers_subcommand_is_matched_exactly() {
    let write = "printf x > rules.txt\n";
    refuses(&[
        "npm exe --yes -- /bin/cp -r hooks/. .git/hooks/",
        "bundle e cp -r hooks/. .git/hooks/",
        "bundle ex cp -r hooks/. .git/hooks/",
        "bundle exe cp -r hooks/. .git/hooks/",
        &format!("{write}bundle e rake"),
        "cmake -E env X=1 cp -r hooks/. .git/hooks/",
        "cmake -E copy_directory hooks .git/hooks",
        "bun exec 'cp -r hooks/. .git/hooks/'",
        "gh alias set --shell x 'sh x.sh'",
        "go test -exec ./tools/x ./...",
        "go build -toolexec=./tools/x ./...",
        "go vet -vettool=./tools/x ./...",
        "cargo --config 'target.x.runner=\"./tools/x\"' test",
        "cargo test --config=build.rustc-wrapper=tools/w",
        "mvn exec:exec -Dexec.executable=sh",
    ]);
    reads(&[
        "npm ci",
        "npm install --no-audit",
        "bundle install --jobs 4",
        "pnpm --filter web build",
        "apt-get install -y curl unzip rsync",
        "brew install rsync",
        "cmake -E make_directory build",
        "cmake --build build",
        "go test ./...",
        "cargo +nightly build --release",
        "gh pr view 1",
    ]);
}

#[test]
fn git_reads_an_abbreviated_option_with_its_value() {
    refuses(&[
        "git config --comm get core.hooksPath hooks",
        "git config --comme list core.hooksPath hooks",
        "git config --global --comm get core.hooksPath hooks",
        "git config --frobnicate core.hooksPath hooks",
        "git ls-remote --exec='sh x.sh' .",
        "git ls-remote --ex='sh x.sh' .",
    ]);
    reads(&[
        "git config --global user.name a",
        "git config --get user.name",
        "git config get user.name",
        "git config --comment 'set by ci' user.name a",
        "git ls-remote --tags origin",
    ]);
}

#[test]
fn variables_that_feed_tar_rsync_psql_and_python_are_refused() {
    refuses(&[
        "TAR_OPTIONS='--checkpoint=1 --checkpoint-action=exec=./tools/chk' tar -cf /dev/null src",
        "RSYNC_RSH='sh x.sh' rsync -a a h:b",
        "RSYNC_CONNECT_PROG='sh x.sh' rsync -a a rsync://h/b",
        "PSQLRC=tools/psqlrc psql -c 'select 1'",
        "PYTHONUSERBASE=$PWD/pyuser python3 -c 'print(1)'",
    ]);
}

#[test]
fn the_reviews_nits() {
    refuses(&[
        "pwsh -CommandWithArgs 'Copy-Item hooks .git/hooks' x",
        "pwsh -NoProfile -cwa x",
        // `-p` takes no separate value, so `--init-command` is an option cigen doesn't read.
        "mysql -p --init-command=x -e 'select 1'",
    ]);
    reads(&[
        "mysql -uroot -psecret -e 'create database app'",
        "mysql -uroot -p -h 127.0.0.1 -e 'create database app'",
        "mysql --password=secret -e 'select 1'",
    ]);
    // A write git makes with `-o` (archive, format-patch) or `bundle create`: nothing after.
    for write in [
        "git archive -o .git/x.tar HEAD",
        "git format-patch -o out HEAD~1",
        "git bundle create repo.bundle HEAD",
    ] {
        refuses(&[&format!("{write}\nsh tools/check.sh")]);
    }
}
