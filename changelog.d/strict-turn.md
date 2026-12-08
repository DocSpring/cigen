### Skipping

- Text another shell runs (`sh -c '…'`, a command substitution, a `for` list or `case` word with one) is read by the
  same grammar as the step, starting from what the step did so far, so a write spelled `\cp`, `c"p"`, behind a leading
  redirection, `xargs`, `builtin` or a function there no longer skips. A job whose step does that now always runs.
- A command cigen doesn't know to run none of its arguments counts as running each program named after it
  (`flock lock cp …`, `taskset -c 0 git config …`, `bundle exec cp …`), and the text after `flock -c`, `script -c` or
  `--command=` is read as a shell's. A package manager is trusted only with a subcommand on its own list, spelled in
  full (`npm ci`, `bundle install`; `npm exe` and `bundle e` count as wrappers), and a build tool's words are targets
  (`make install` is read as before). `cmake -E` but for commands that run nothing, go's `-exec`, `-toolexec` and
  `-vettool`, cargo's `--config`, a gh shell alias (`--shell`, `!…`, `gh alias import`), maven's `exec:` goals, apt's
  `-c` and most `-o` settings in any case, npm's `--script-shell`, `--node-options` and `--userconfig`, abbreviated too,
  an `npm_config_*` variable or `npm config set` key outside a short list (`npm conf set` too, as npm takes a command's
  prefix), helm's `--post-renderer`, git's `ext::` URLs, `GIT_ALLOW_PROTOCOL` and an `rsync -e` value holding a quote
  make the job always run.
- An inline program is read to tell what it may do. A `sed` filter script, an `awk` program with no `system`, pipe or
  `@`, and a `python -c`, `ruby -e` or `node -p` that only prints literals and names are read; `sed -i` and `awk`
  with a `>` count as writes; any other (`python -c 'import os; …'`, `perl -e`, `sed 's/a/b/e'`) makes the job always
  run, as does an option after the code (`node -p 1 -r ./tools`), a versioned interpreter (`php8.3 -r`),
  `osascript -e` and PowerShell's `-Command`. A database client is read from a list of options, and its SQL may hold no
  client command or word that runs a program or writes a file: `psql -c '\! …'`, `psql -f`, `sqlite3 db '.sh …'` and
  `COPY` make the job always run, `psql -c 'select 1'` doesn't.
- `git clone -c` and `--config` are checked like `git -c`, and `git clone`/`init --template` and `--upload-pack` make
  the job always run, abbreviated too (`--templ=`), as does `ls-remote --exec`. Each `git config` option is read against
  git's own list with the value it takes (`--comm get` is `--comment get`), and one not on it makes the job always run.
  `git archive -o`, `format-patch -o` and `bundle create` count as writes. Only git subcommands that run nothing they're
  given are read: `rebase -x`, `bisect run`, `grep -O`, `submodule foreach`, `difftool`, an alias and any subcommand
  cigen doesn't know make the job always run.
- A quoted program name after a wrapper (`flock lock "cp" …`), a package manager's option before `exec`
  (`pnpm --silent exec`), tar's, rsync's, ssh's, scp's and sftp's options that run a program (`tar --to-command`,
  `rsync -e`, an `ssh -o` setting outside a short list, ssh's options after the host, `scp -D`, `sftp -b`),
  `TAR_OPTIONS`, `RSYNC_RSH`, `RSYNC_CONNECT_PROG`, and `PSQLRC` or `PYTHONUSERBASE` naming a path in the project,
  `env --split-string=` and `sudo -s` make the job always run. A function named like a writer no longer hides it, and a
  function defined in a command substitution stays there.
- More writers are known (`shuf -o`, `iconv -o`, `find -fprint`, `openssl -out`, `split`, `link`, `cpio`, `bsdtar`,
  a compressor without `-c`, `python -m zipfile`), a written file's name counts anywhere in a later word
  (`make -frules.txt`), and a build tool (`make`, `cmake`, `ninja`, `just`, `task`, `rake`) after any write, a log
  included, makes the job always run, behind a wrapper or by its path too (`nice make`, `/usr/bin/make`): a
  committed build file may include it.
