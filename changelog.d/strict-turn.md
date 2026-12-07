### Skipping

- Text another shell runs (`sh -c '…'`, a command substitution, a `for` list or `case` word with one) is read by the
  same grammar as the step, starting from what the step did so far, so a write spelled `\cp`, `c"p"`, behind a leading
  redirection, `xargs`, `builtin` or a function there no longer skips. A job whose step does that now always runs.
- A command cigen doesn't know to run none of its arguments counts as running each program named after it
  (`flock lock cp …`, `taskset -c 0 git config …`, `bundle exec cp …`), and the text after `flock -c`, `script -c` or
  `--command=` is read as a shell's. Package managers and build tools take subcommands (`make install` is read as
  before).
- An inline program is read to tell what it may do. A `sed` filter script, an `awk` program with no `system`, pipe or
  `@`, and a `python -c`, `ruby -e` or `node -p` that only prints literals and names are read; `sed -i` and `awk`
  with a `>` count as writes; any other (`python -c 'import os; …'`, `perl -e`, `sed 's/a/b/e'`) makes the job always
  run. A database client's `-c` is SQL: `psql -c '\! …'` makes the job always run, `psql -c 'select 1'` doesn't.
- `git clone -c` and `--config` are checked like `git -c`, and `git clone`/`init --template` and `--upload-pack` make
  the job always run.
- More writers are known (`shuf -o`, `iconv -o`, `find -fprint`, `openssl -out`, `split`, `link`, `cpio`, `bsdtar`,
  a compressor without `-c`, `python -m zipfile`), a written file's name counts anywhere in a later word
  (`make -frules.txt`), and a build tool (`make`, `cmake`, `ninja`, `just`, `task`, `rake`) after any write, a log
  included, makes the job always run: a committed build file may include it.
