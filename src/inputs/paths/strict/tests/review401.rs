//! The review of #401: a function from a subshell, git's abbreviated options, quoted program
//! words, a package manager's options before `exec`, programs that run an option's value, a
//! build tool behind a wrapper, database clients and inline programs read positively.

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
fn a_function_from_a_subshell_hides_no_writer() {
    refuses(&[
        ": $(cp() { :; })\ncp -r hooks/. .git/hooks/",
        "x=$(cp() { :; }; echo)\ncp -r hooks/. .git/hooks/",
        "sh -c 'cp() { :; }'\ncp -r hooks/. .git/hooks/",
        "(cp() { :; })\ncp -r hooks/. .git/hooks/",
        "if false; then cp() { :; }; fi\ncp -r hooks/. .git/hooks/",
        "true || cp() { :; }\ncp -r hooks/. .git/hooks/",
        "cp() { :; }\nunset -f cp\ncp -r hooks/. .git/hooks/",
    ]);
    reads(&[": $(f() { echo a; }; f)", "f() { echo a; }\nf"]);
}

#[test]
fn git_reads_an_abbreviated_option_as_the_whole_one() {
    refuses(&[
        "git clone -q --templ=tmpl . cl",
        "git clone -q --conf=core.hooksPath=../hooks . cl",
        "git clone -q --con=core.hooksPath=../hooks . cl",
        "git clone --upload=x . cl",
        "git fetch -q --upload-pa=x .",
        "git init --templ=tmpl",
        "git clone --conf core.hooksPath=../hooks . cl",
    ]);
    reads(&[
        "git clone --depth 1 https://example.com/r.git r",
        "git clone --config=user.name=a . cl",
        "git fetch --prune origin",
        "git clone --quiet --no-tags . cl",
    ]);
}

#[test]
fn a_quoted_program_word_is_read_unquoted() {
    refuses(&[
        "flock lock.log \"cp\" -r hooks/. .git/hooks/",
        "flock lock.log c'p' -r hooks/. .git/hooks/",
        "flock lock.log \"/bin/cp\" -r hooks/. .git/hooks/",
        "pnpm exec 'cp' -r hooks/. .git/hooks/",
        "bundle exec \"cp\" -r hooks/. .git/hooks/",
        "taskset -c 0 \"git\" config core.hooksPath hooks",
        "flock l \"python3\" -c 'import os'",
        "bundle exec \"$P\" a b",
        "pnpm exec \"$P\" a b",
    ]);
}

#[test]
fn a_package_managers_options_dont_hide_exec() {
    refuses(&[
        "pnpm --silent exec cp -r hooks/. .git/hooks/",
        "npm --yes exec cp -r hooks/. .git/hooks/",
        "npm -y exec cp -r hooks/. .git/hooks/",
        "yarn --silent run cp -r hooks/. .git/hooks/",
        "uv --quiet run cp -r hooks/. .git/hooks/",
        "poetry -q run cp -r hooks/. .git/hooks/",
        "mise -q exec -- cp -r hooks/. .git/hooks/",
        "bundle _2.5.0_ exec cp -r hooks/. .git/hooks/",
        "corepack pnpm exec cp -r hooks/. .git/hooks/",
        "corepack yarn exec cp -r hooks/. .git/hooks/",
        "pnpm --filter web exec cp -r hooks/. .git/hooks/",
    ]);
    reads(&["pnpm --filter web build", "npm ci --silent", "make -j4 all"]);
}

#[test]
fn tar_git_rsync_and_scp_options_that_run_a_program_are_refused() {
    refuses(&[
        "tar -cf /dev/null --checkpoint=1 --checkpoint-action=exec='sh x.sh' src",
        "tar -cf /dev/null --checkpoint=1 --checkpoint-a=exec='sh x.sh' src",
        "tar -xf a.tar --to-command='sh x.sh'",
        "tar -I 'sh x.sh' -cf a.tar src",
        "tar -cIzstd -f a.tar src",
        "tar --use-compress-program='sh x.sh' -cf a.tar src",
        "tar -cf a.tar -F x.sh -M src",
        "tar -cf a.tar --info-script=x.sh -M src",
        "tar -cf a.tar --new-volume-script=x.sh -M src",
        "tar -cf h:a.tar --rsh-command=x.sh src",
        "tar cIf x.sh a.tar src",
        "git rebase -q --root -x 'sh x.sh'",
        "git rebase --exec='sh x.sh' main",
        "git rebase --exe='sh x.sh' main",
        "git bisect run sh x.sh",
        "git difftool -x 'sh x.sh'",
        "git difftool --extcmd='sh x.sh'",
        "git grep -O'sh x.sh' a",
        "git grep --open-files-in-pager='sh x.sh' a",
        "git submodule foreach 'sh x.sh'",
        "git archive --exec='sh x.sh' --remote=. HEAD",
        "git filter-branch --tree-filter 'sh x.sh' HEAD",
        "git push --receive-pack='sh x.sh' . HEAD:x",
        "git frobnicate",
        "rsync -e 'sh x.sh' a h:b",
        "rsync -avze 'sh x.sh' a h:b",
        "rsync --rsh='sh x.sh' a h:b",
        "rsync --rsync-path='sh x.sh' a h:b",
        "scp -S x.sh a h:b",
        "scp -o ProxyCommand='sh x.sh' a h:b",
        "ssh -o ProxyCommand='sh x.sh' h true",
        "ssh -F ssh_config h true",
    ]);
    reads(&[
        "tar -czf a.tar.gz src",
        "tar czf a.tar.gz src",
        "tar --create --gzip --file=a.tar.gz src",
        "tar -xzf a.tar.gz -C out",
        "git rebase main",
        "git status",
        "git log --oneline -5",
        "git grep -n foo",
        "git submodule update --init --recursive",
        "git push origin HEAD",
        "rsync -avz a/ b/",
        "rsync -az -e ssh a/ h:b/",
        "rsync -az -e 'ssh -p 2222' a/ h:b/",
        "scp -o StrictHostKeyChecking=no a h:b",
    ]);
}

#[test]
fn a_build_tool_behind_a_wrapper_or_path_after_a_write_is_refused() {
    let write = "printf 'all: ; sh tools/%s\\n' check.sh > rules.txt\n";
    for tool in [
        "nice make all",
        "/usr/bin/make all",
        "env make all",
        "timeout 60 make all",
        "sudo make all",
        "flock l make all",
    ] {
        refuses(&[&format!("{write}{tool}")]);
    }
}

#[test]
fn database_clients_are_read_positively() {
    refuses(&[
        "sqlite3 :memory: '.sh sh x.sh'",
        "sqlite3 :memory: '.she sh x.sh'",
        "sqlite3 :memory: '.sys sh x.sh'",
        "sqlite3 :memory: \".output '|sh'\" 'select 1'",
        "sqlite3 :memory: '.once |sh'",
        "sqlite3 :memory: '.read x.sql'",
        "sqlite3 -cmd '.read x.sql' :memory:",
        "sqlite3 -init x.sql :memory:",
        "sqlite3 :memory: '.load ./x'",
        "sqlite3 :memory: \"select edit('a', 'sh x.sh')\"",
        "sqlite3 :memory: \"select writefile('x', 'y')\"",
        "sqlite3 :memory: 'select 1;\n .sh x'",
        "psql -o '|sh x.sh' -c 'select 1'",
        "psql -L x.log -c 'select 1'",
        "psql -c '\\! sh x.sh'",
        "psql -c \"copy t to program 'sh x.sh'\"",
        "psql -c \"COPY t TO '/tmp/x'\"",
        "psql -f x.sql",
        "psql --comm='select 1'",
        "mysql -e 'system sh x.sh'",
        "mysql -e 'tee x.log'",
        "mysql -e 'pager sh x.sh'",
        "mysql -e 'source x.sql'",
        "mysql --pager='sh x.sh' -e 'select 1'",
        "mysql -e \"select 1 into outfile '/tmp/x'\"",
    ]);
    reads(&[
        "psql -h localhost -U postgres -c 'select 1'",
        "psql -X -q -v ON_ERROR_STOP=1 -c 'create database app'",
        "mysql -h 127.0.0.1 -uroot -e 'create database app'",
        "sqlite3 app.db 'select count(1) from t'",
    ]);
}

#[test]
fn an_option_after_inline_code_is_refused() {
    refuses(&[
        "node -p 1 -r ./tools",
        "node -e 'console.log(1)' --require ./tools",
        "node -p 1 --import ./tools/x.mjs",
        "ruby -e 'puts 1' -r./tools/x",
        "ruby -e 'puts 1' -I tools",
    ]);
    reads(&[
        "node -p 1",
        "ruby -e 'puts 1'",
        "node -e 'console.log(1)' a b",
    ]);
}

#[test]
fn wrappers_and_interpreters_the_review_found() {
    refuses(&[
        "env --split-string='cp -r hooks/. .git/hooks/'",
        "env --sp='cp -r hooks/. .git/hooks/'",
        "sudo -s 'cp -r hooks/. .git/hooks/'",
        "sudo -i 'cp -r hooks/. .git/hooks/'",
        "sudo -E -s 'cp -r hooks/. .git/hooks/'",
        "sudo --shell 'cp -r hooks/. .git/hooks/'",
        "ruby3.3 -e 'system(\"sh x.sh\")'",
        "php8.3 -r 'system(\"sh x.sh\");'",
        "perl5.38 -e 'system(\"sh x.sh\")'",
        "pypy3 -c 'import os; os.system(\"sh x.sh\")'",
        "osascript -e 'do shell script \"sh x.sh\"'",
        "tsx -e 'require(\"./x\")'",
        "Rscript -e 'system(\"sh x.sh\")'",
        "lua -e 'os.execute(\"sh x.sh\")'",
        "pwsh -c 'Copy-Item -Recurse hooks/. .git/hooks/'",
        "pwsh -Command 'Copy-Item -Recurse hooks/. .git/hooks/'",
    ]);
}
