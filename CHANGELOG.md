# Changelog

Each release's section is its GitHub release notes.

## 0.4.0

### Upgrading

- On GitHub Actions the `rust`, `node`, `ruby`, `python`, `playwright` and `kache` modules now save their caches only on
  a `push`, `workflow_dispatch` or `schedule` run of `save_branch`, or the `closed` run of a pull request merged into
  it; every other ref restores what it saved. Unset, `save_branch` is the repository's default branch on GitHub and
  `main` on CircleCI, which has no value for the default branch: there, set it if your default branch is another, or the
  `ruby`, `playwright` and `kache` modules never restore another branch's cache. Set `save_branch` if your pull requests
  merge into another branch, or `save_branch: "*"` to let every branch save on GitHub as before (CircleCI refuses it).
  The `node` module's GitHub cache has a new key, so its first run misses, and every job that uses one of these modules
  reruns once, on GitHub Actions and CircleCI alike, since `save_branch` is in each job's hash.
- Every hash changes once: files now hash by git object ID (hash format 2), so every recorded pass misses once after
  upgrading, and every job runs once. The `--cache` file's format moves to version 3, and an older cache
  is ignored.
- The `services` module turns off each server's flush to disk on every commit, which a CI container thrown away after
  the job never needs: Postgres runs with `fsync`, `synchronous_commit` and `full_page_writes` off, MySQL and MariaDB
  with `innodb_flush_log_at_trx_commit = 0` and `sync_binlog = 0` (and `innodb_doublewrite = OFF` on CircleCI), and
  Redis with no snapshots or append-only file (#494). Only a crash would lose data; queries see the same data. Set
  `durable: true` to keep the defaults. Every job that uses the module reruns once, as what it runs changed.
- Every job that names a top-level service reruns once, on either provider: how the providers render a service (a
  version, bumped now that CircleCI renders `entrypoint` and `command`) goes into the job's hash with the service's
  definition, so a job that passed without its service's command can't skip once the command runs.

### Skipping

- Inside a local action (`uses: ./path`), `$GITHUB_ACTION_PATH` and `${{ github.action_path }}` are read as that
  action's own directory, a nested action's included, so a job using one can skip. `run: $GITHUB_ACTION_PATH/script.sh`
  run as the command, even with no shebang, hashes the script, and an input may reach it through the step's `env:`. A
  `..` under it hashes a shell script it reaches elsewhere in the repository
  (`sh "$GITHUB_ACTION_PATH/../shared/s.sh"`), read as the action's own files are. Each of these made the job always run
  before. A path that leaves the repository, a `cd` to the action path, an input in `env:` that sets `PATH`, `BASH_ENV`
  or another variable that changes what runs, a `${{ env.… }}` expression in the action, and the action path passed in
  `with:` still make it always run.
- A step that sets `APT_CONFIG` to a project file (for one command, with `export` or `env`, or in `$GITHUB_ENV`) makes
  its job always run, as apt's `-c` does: apt's configuration can make it run a program from the checkout. Before, the
  job could skip after that program changed (#440).
- On GitHub Actions under the planner, a job's `artifacts:` hands its outputs to the jobs that need it, and lets it
  skip while one of them runs. When it passes, it packs the paths into a tar, uploads it as the run artifact
  `cigen-outputs-<job>`, and saves the same tar as its pass in the Actions cache. Each job that needs it unpacks the
  outputs after its checkout: from the artifact when the job ran, from the cache entry when the plan skipped it. A
  missing output fails the job with the cause and the fix. Only files git doesn't track are handed on, so a file in the
  commit always comes from the job's own checkout, and an earlier job's untracked copy in a kept workspace is deleted
  before unpacking. A symlink, a git repository or a submodule anywhere in an output fails the producer, and a symlink
  at or above an output in the dependent's checkout fails the dependent.
  `cigen generate` warns (`GITHUB_ARTIFACTS_HANDED_TO_NO_JOB`) when a producer or a job that needs it can't take part. The job skips while a dependent runs only when nothing else
  crosses the edge (no `needs` read, download or shared cache, the `after` checks). Producer and dependents run on
  Linux runners outside containers. See the skipping docs.
- A command substitution in a `case` pattern (`case x in $(sh "$S")) …`) is now read as the step's own command, as one
  in the `case` word already was: bash runs it to expand the pattern. Before, its commands went unread (#499).
- A redirection, `tee` or other write into `.git`, `.cargo`, `.bundle`, `.config` or `.husky`
  (`echo x > .git/hooks/pre-commit`) now makes the job always run, as a copy there already did: it changes what a
  later git or cargo command runs (#499).
- A job that builds a Docker image now hashes the build's context and its Dockerfile, so editing the Dockerfile or a
  file the image copies reruns it, where before only files its steps named did. This covers `docker build`,
  `docker buildx build`, `docker image build` and `docker builder build` (or `podman`) in a script, from every directory
  the step may be in, and `docker/build-push-action`, whose missing `context` or `.` is the whole project. `.dockerignore`
  isn't read, so every file under the context counts, and a Dockerfile's own `<Dockerfile>.dockerignore` is hashed. A build cigen can't read makes the job always run: a context or
  Dockerfile from a variable, an expression, a URL or a Git remote, one out of the project or not in it,
  `docker buildx bake`, compose builds, `--build-context` and the action's `build-contexts`.
- A variable in a `docker build` tag, build argument, label, platform, target, cache or progress option no longer makes
  the job always run (#552): `docker build -t "img:$GITHUB_SHA" .` can skip.
- A run step with a GitHub conditional expression, `${{ matrix.project == 'webkit' && '--workers=1' || '' }}` or a
  chain of `&& '<literal>' ||` terms, no longer makes its job always run: its value is always one of its string
  literals, so the step is read once with each (#467). The literals must be plain words or empty; any other
  expression still always runs the job.
- `find … -delete` keeps to the same confined shape as `find … -exec rm`: one that starts from `/` or `..`, follows
  links (`-L`), or uses a test cigen doesn't read now makes the job always run, where before it was read. So does a
  step that defines a function named `find`, which could feed a `xargs rm` its own list.
- A step that deletes what `find` finds no longer costs the job its skips (#434):
  `find … -exec rm -rf -- {} +` (or `-execdir`, `'{}'`, `';'`, `\;`), `find … -delete` and
  `find … -print0 | xargs -0 rm -rf --` are read, since neither `find` nor `rm` runs anything it's given. Only a shape
  whose targets stay inside where `find` starts is read: relative paths without `..`, nothing followed through a
  symlink, tests by name, path, type or depth (a quoted glob such as `-name '*.pyc'` included), `rm` with only its
  delete options, and `xargs -0` straight after one plain `find … -print0`. A lone `{}` is a plain word, as bash reads
  it, rather than a brace expansion. A delete can widen what a later tool reads (an `.eslintignore` removed): list
  what it then reads in `inputs`.
- An input glob matches through a tracked symbolic link to a directory, as a shell would (#517): with a link
  `linkdir`, `linkdir/**` matches every file behind it and `**/*.yml` the YAML files there, so editing one reruns the
  job. An exclude still matches each file by its own path only. Before, a glob matched nothing behind a link and the
  job skipped.
  Jobs with such globs hash differently once after upgrading.
- In a git work tree a file hashes by the blob `git add` would store for it, its mode, and the attributes and config
  that decide its checkout's bytes (`text`, `eol`, `filter` and its driver's config, `working-tree-encoding`, `ident`,
  the legacy `crlf`, `core.autocrlf`, `core.eol`). On GitHub Actions, once the checkout guard has passed, the IDs come
  from the index without reading the files; elsewhere from the disk through `git hash-object`, so an unstaged edit still
  moves the hash and a clean laptop tree hashes as CI does. Making an input executable now reruns the job, and so does
  changing a clean filter's config. A tracked file a sparse checkout left off the disk hashes by the index's ID.
- `cigen hash` and the GitHub planner's hash step ask git about each repository's files once for the config and every
  job, rather than once per path. With this release's other changes, the planner's hash step on cigen's own repository
  takes about 1.2 s in a full checkout, from 6 s, and about 3 s in a sparse one, from 11.8 s.
- A glob through a link to a directory counts the link's text as well as the files it matches there (#539). Adding a
  link, or pointing one elsewhere, onto files the glob already matched by their own paths now reruns the job; before,
  the job skipped though it saw new files through the link. A link out of the repository counts by its text when the
  glob starts with its name (`ext/**`), and `cigen explain` lists each counted link.
- A glob through a loop of links to directories matches the files it reaches round the loop, up to 16 links deep, and
  no longer lists the links in it, which made every job that globbed through such a loop rerun when the loop changed.
- The warning for an exclude that removes nothing adds that excludes match each file by its own path, not through a
  link.
- Under a GitHub merge queue, a `skip: planner` workflow no longer runs a third time on `main` the jobs its merge group
  just passed. The merge group's gate uploads `cigen-passes-<attempt>`, and the push of that commit to the default
  branch finds the run through the Actions API, skips each job listed with exactly its planned hash, and records it.
  Anything uncertain runs the jobs, and so does a job that reads more of the `github` context than what every event
  shares (its commit, repository and run), reads the checked-out branch through git (`git branch --show-current`), or
  needs one that does: a step only on `push` still runs on `main`. A module's own cache-save condition doesn't count.
  The plan job gets `actions: read` in its own `permissions` block.
- Under a merge queue (the default `on:` includes `merge_group`), a simple `skip: planner` job takes about 3,240 bytes
  of the workflow file, a little less than without one (about 3,300): the gate's record steps write the merge group's
  passes list, and each pass's cache save reads its record step's result. `cigen generate` warns from about 140 such
  jobs and refuses from 156, against GitHub's 512,000-byte limit, saying to split the jobs into more than one workflow.
- A `node` module job whose local package is reached through a symbolic link git tracks
  (`"@scope/api": "link:packages/client-ts"`, with `packages/client-ts` a link to `../../packages/client-ts`) can skip
  (#445). The package is read where the link leads, and the link itself is an input, so changing the package or
  pointing the link elsewhere reruns the job. A local package reached through a link that leaves the project, is
  absolute or dangles makes the job run every time, where before a `file:` path through one could skip while the
  files outside changed.
- In a sparse checkout, the node module follows a local package through a symbolic link the checkout left out, as it
  does in a full one, so a change to the local packages that one names reruns the job. Before, the left-out link
  looked like no path at all and those packages weren't hashed. Such jobs hash differently once after upgrading.
- A config generated into a folder above its project (`cigen generate --config app/.cigen --output .`, or
  `--base-dir app --output .`) hashed with the config at the output directory's root, if there was one, so a change
  to the project's inputs could leave its jobs skipped. Every generated `cigen hash`, `cigen plan` and `cigen flags`
  now names the project with `--base-dir <project>`, and the header's `# Regenerate with:` line runs from the output
  directory (#439).
- In a sparse, blobless checkout, hashing fetches the symbolic links a sparse checkout left out together, a fetch per
  round of directory links, rather than one fetch per link: Vite's lint job hashes with 2 fetches rather than 7, in
  1.3 s rather than 2.8 s.
- Steps from a Rails CI that made every job always run, though none decides which project files run, are read
  (#431):
  - A command substitution's commands are read as the step's own, so a value cigen can't see inside one stands where
    it would stand in the step (`name=$(basename "$(dirname "$dir")")`,
    `MODEL_DIR="$(echo "$dirs" | tr '\n' ',')" bin/rake annotate:clean`); `X=$(sh $S)` still makes the job run.
    `basename` and `dirname` join the commands that run nothing.
  - An inline `sed`, `awk` or one-line print that cigen proves only filters may follow a pipe
    (`getent hosts db | awk 'NR == 1 { print $1 }'`), and its `$` and glob characters are its own text.
  - A subshell after `!` is read when nothing in it changes directory (`if ! (bin/rails runner x); then …`).
  - `ruby -e` may print a constant or its predicate in a string (`"#{RubyVM::YJIT.enabled?}"`) after a
    `--disable=…` option.
  - On GitHub, an expression whose value is a plain token (`github.run_id`, `run_number`, `run_attempt`, `sha`,
    `job` and `event_name`, `job.check_run_id`, `runner.os`, `runner.arch`) is read as a variable, and may name the
    file a copy or a redirection writes in the project (`cp tmp/report.json tmp/report-${{ job.check_run_id }}.json`);
    no later command of the step may run what was written there.
- A step that runs a script writing `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV` (`sh tools/setup_path.sh`, adding the
  project's `bin` to `PATH`) now makes the job always run when a later step runs a command (#523). Before, a later
  `make` could run the project's `bin/make` while the job skipped. cigen doesn't read the script: it searches each file
  a step names for the three names, so a name the script builds, a script it runs, a task runner's file and a local
  action's steps still get past it (#529). `cigen validate` gives this reason's own advice.
- `set -- <words>` is read: the words after `--` set the positional parameters, which are data, so a step that takes
  the first match of a glob with `set -- tests/*.rs` no longer makes the job always run (#553). A word there that
  expands is still refused, and `$1` is a value cigen can't see wherever it stands, as any variable is. A `-e` after
  `--` no longer reads as turning errexit on.
- A sparse planner hashes a local action reached through a symbolic link to its folder (`uses: ./acts/check` with
  `acts` linking to `.github/actions`), and a step's script through a link to a submodule the checkout left out, as a
  full checkout does. Before, both made the job always run under a sparse planner. Jobs with a local action through a
  link hash differently once after upgrading.
- In a sparse checkout, a symbolic link the checkout left out is hashed from git as it is in a full checkout: its
  text, where it leads (through other left-out links) and what it reaches. A job with such a link among its inputs can
  skip there now; only a link git can't give (a blob it can't fetch) makes the hash a value used once.
- A symbolic link's target file hashes as an input file does, by its git blob and the attributes that decide its
  checkout bytes, so a `.gitattributes` change to it (`eol`, a filter) moves the hash, in a full checkout or a sparse
  one. Jobs that read links hash differently than in the last release, so each runs once after upgrading.
- A sparse planner (`planner: { checkout: sparse }`) hashes a local action whose steps use `$GITHUB_ACTION_PATH`, and a
  step's script reached through a link to a folder it left out (`bin -> scripts`, `run: sh bin/run.sh`), from git as
  a full checkout does, so those jobs can skip there. A script named through a link inside the project counts as the
  file it leads to (`scripts/run.sh`), in a full checkout too: such jobs hash differently once after upgrading.
- Steps that run nothing from the checkout no longer make a job always run: a backslash in double quotes
  (`printf "a\tb\n"`), a brace group of literal words (`--exclude={"*.br","*.gz"}`), a quoted pattern as an option's
  value (`tar --exclude='*.br'`, `find -name '*.rb'`), a glob among `tar`'s files (`public/packs*`), and a write to
  `/etc/hosts`, apt's pins, or apt's settings, sources and mirror list or dockerd's `daemon.json` when cigen reads all
  of what's written (`printf '…' | sudo tee /etc/apt/apt-mirrors.txt`) and every setting and line in it is one that runs
  nothing. Any other write outside the project, however its path is spelled (`/etc/apt/./apt.conf`, `/etc//apt/…`,
  `../../../etc/apt/…`), a copy included, makes the job always run even as a step's last command, except anything but a
  dotfile in or under `/tmp` or `$RUNNER_TEMP` and a log or report directly in the home directory; a later step that
  runs such a file or points a program at it makes the job always run too, and so does a path through a committed
  symbolic link that leads out of the project. A copy's directory counts written in an option too
  (`cp --target-directory=/tmp/d`, `tar -C/tmp/u`). An extraction that keeps its members' absolute or `..` paths
  (`tar -P`, `--absolute-names`, `bsdtar -P`, `unzip -:`, `7z -spf`) and a script run from a temporary directory
  (`sh /tmp/d/x.sh`) make the job always run, and so does any word naming a path under a temporary directory an
  `actions/cache` or `actions/download-artifact` step restored into (`nohup /tmp/d/x`). Only an option that names a
  directory counts as a copy's target, so `rsync --exclude=/node_modules` and `tar -C./build` keep a job skipping. A
  file written into a folder of the home directory now makes the job always run. On CircleCI that includes a
  `persist_to_workspace` root in the home directory (`echo x > ~/ws/target`): use a root under `/tmp` (`root: /tmp/ws`),
  which keeps the job skipping.
- A script a step names with a backslash or a space in its quoted name (`sh "tools\run.sh"`, `sh "tools/a b.sh"`)
  is hashed under the name bash uses, and so is one with a space written as `$'…'` or `\ ` (#450).
- Every warning that a step makes its job always run now names a spelling cigen reads instead, most often a script
  file the step runs by name (`bash ci/step.sh`).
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
- Modules and steps read the project's files as CI's checkout has them. A file git ignores (a local `Cargo.lock`, a
  `.node-version` only you have, build output a step names) no longer changes which lockfile or version a module picks,
  or a job's hash. An untracked file git doesn't ignore still counts, as before the first commit. Your repository
  decides, never a nested one inside it that isn't a submodule. A tracked file a sparse checkout left off the disk is
  an error rather than "not there".
- In a sparse checkout that left a `.gitattributes` out, an untracked `.gitattributes` on disk makes the hash a value
  used once, so the job runs, instead of being ignored.
- In a partial clone, a blob the remote won't serve makes only its own file unreadable, rather than every file fetched
  with it. cigen's fetches no longer start `git maintenance` in your repository.
- In a sparse checkout, a file planning reads that the checkout left off the disk (a module's lockfile or version file,
  a script a step names) is read from git as the commit has it, rather than being an error. In a partial clone
  (`--filter=blob:none`) cigen fetches the blobs it needs from the promisor remote in one batch (a whole workspace's
  manifests at once), with the credentials git already has, or with `CIGEN_CHECKOUT_TOKEN` (sent only to an `https://`
  remote, as a header scoped to its URL, never written to `.git/config`). A file git can't give makes the hash a value
  used once, so the job runs.
- On GitHub Actions the checkout check accepts a skip-worktree file a sparse checkout left off the disk; one still on
  disk, and any assume-unchanged file, still make the hash a value used once.
- In a sparse checkout, a script a step names that the checkout left out still adds the toolchains its commands use; a
  tracked link whose target the checkout left out reads and hashes that target from git; and a left-out `.gitattributes`
  is fetched before hashing, so an eol change there moves the hash.
- A number no longer makes a job always run (#430): the processor count (`$(nproc)`) and arithmetic on it and literal
  numbers, as the value of an option that takes a count (`bundle install --jobs $(($(nproc) - 1))`, `make -j$(nproc)`;
  `-n` and `-P` only for `xargs`, `pytest` and the parallel_tests commands) or in a `$GITHUB_ENV` line
  (`echo "N=$(($(nproc) / 2))" >> "$GITHUB_ENV"`). After any other option (`python -u $((2+2))`, `make -f $(nproc)`),
  arithmetic on a variable and a bare number still do.
- `compgen -G 'tmp/*.json'` with the glob quoted and inside the project no longer makes a job always run, and the glob
  is an input, inside a command substitution too, so adding or removing a tracked file it matches reruns the job. Any
  other compgen still does.
- `validate`'s `job_never_skips` warning and `explain` say why such a job always runs as `generate` does, quoting the
  step and the word, in place of "a directory cigen can't place".
- A `run:` step cigen can't read all of can be vouched for with `vouch: "<reason>"` beside its `run:` (#431): what
  cigen refused in it becomes a note, so its job can skip. The reason and the step's text are hashed, and every file the
  step names still is, from where it runs too (`"$PWD/tools/m.sh"`, `${PWD}/…`, `$(pwd)/…`), as are the files a glob
  among its words matches and every file under a project directory it names (`cp -r tools /opt/tools`). A step that
  may change directory stays refused, as does one whose text may write settings a later step reads (`git config`,
  `.git/`, `.npmrc`, `npm config` and the like).
- A vouch covers that step only, not what it leaves behind. cigen didn't see what the rest of it wrote (a project file,
  a program on `PATH`, a `.pth` file), so every later step that runs anything makes the job run unless it's vouched for
  too or moved before it, and every step after one whose text names `$GITHUB_ENV`, `$GITHUB_PATH`, `$BASH_ENV` or a
  workflow command is refused unless vouched for too. A later `uses:` step (an action, local or `docker://`) or
  `- modules:` step can't hold a vouch and may run a program the vouched step replaced, so it makes the job run until
  it moves before the vouched step, and so does a step a module adds at the end of the job that runs in its shell
  (kache's `Stop kache` on CircleCI), which can't move. A vouched step in a command counts before every step of the
  job, whatever the order. The key never reaches the generated workflow.
- GitHub's old workflow commands make the job always run in any letter case and with parameters
  (`::set-env name=PATH::…`, `::ADD-PATH::`), not only as `::set-env::` and `::add-path::` (#532). So does
  `ACTIONS_ALLOW_UNSECURE_COMMANDS` set to anything but `false` in an `env:` or written to `$GITHUB_ENV`: any step may
  then print a command cigen can't see, such as one a `printf` builds.
- A file one step writes in the project and a later step of the same job runs (`curl … > out.sh`, then `sh out.sh` in
  the next step; `curl -o gen.sh`, or a copy to a named file) now makes the job always run (#500). Before, only writes
  outside the project were carried to later steps. After a step that writes files cigen can't list from its words, any
  later command that may run something makes the job always run too: a download named by its URL (`wget URL`,
  `curl -O`), `git clone`, `checkout` or `pull`, an extraction, a directory copy (`cp -r`, `rsync -a`), a write into
  a name cigen can't see (`curl -o "$OUT"`, `> out-${{ github.job }}.sh`), and a copy found inside another command
  (`aws s3 cp`). A local composite action whose steps name a file an earlier step wrote does as well. A package tool's
  `install` (`npx playwright install chromium`) writes nothing cigen counts.

### Commands

- `cigen analyze`'s `pr-concurrency-cancel` reads `pull_request_target` workflows as it reads `pull_request` ones, and
  fires on a workflow concurrency group that doesn't cancel in progress (`cancel-in-progress` absent or `false`),
  adding `cancel-in-progress: true` to a group block and prompting for a plain-string group (#375, #376).
- `setup-cache` reads the steps of the local composite actions a job uses, one level deep, and stays quiet when one
  of them caches or can't be read (#387).
- A `cigen analyze` rule can credit the person whose idea it is (`credit:` in `analyze/rules/<id>.yml`: a name, an
  `https://` link to where they made the point, and an optional note), and its findings carry it in the JSON report.
  Rules cigen thought of itself leave it out.
- `cigen analyze` has a `pin-reusable-workflows` rule: a job that calls a reusable workflow in another repository by
  a tag or branch (`uses: owner/repo/.github/workflows/x.yml@v2`) gets a finding whose `pin` edit `--fix` resolves to
  the commit the ref points to now, as `pin-actions` does for a step's action (#374).
- `cigen generate --base-dir <dir>` generates a config for another project than the folder that holds it, with
  `validate`'s rules: `cigen generate --config ../trial/cigen.yml --base-dir .` checks the modules and writes the
  workflows in the repository here, and warns that CI's checkout won't have the config until it's copied in (code
  `config_outside_base_dir`). A config in a folder of the project (`--config ci/cigen.yml --base-dir .`) is named by
  its path from the project in the generated `cigen hash` steps. The default is unchanged.
  An outside config where the repository has its own at the path the hash steps read is refused (code
  `config_shadowed`), since CI would hash with the repository's config, and a config linked from outside the
  repository warns too. A config path a generated command can't name (a folder with a space) is refused by
  `validate` as by `generate`, with a message that names the path.
- `cigen generate` refuses to overwrite a workflow or CircleCI config that another config generated into the same
  directory (code `generated_file_owned`), naming both configs. Before, two configs with a workflow of the same name
  silently overwrote each other's file, and the first config's jobs stopped running. `generate --check` refuses the same
  way. A file whose config was moved or renamed is still taken over.
- `cigen plan --github-queue-run` finds the merge group run that tested the pushed commit; `--github-decide` takes
  `--queue-passes` and `--queue-run`, and `--hash` no longer needs `--store-url`. With no `--hash`, `--github-decide`
  reads the jobs' hashes from `$RUNNER_TEMP/cigen/plan-hashes`, which `--github-hashes` writes in the same job.
- `cigen generate --output` above the project must be the root of the repository it's in, where CI runs the
  generated steps: an output between the two (`--output packages` for `packages/x`), or above the repository, gave
  those steps a wrong `--base-dir` without a word. It's now refused (code `output_not_repository_root`), naming the
  root to use.
- `cigen analyze` has a `short-jobs` rule (#495): two jobs on the same runner that each run one short command (one
  single-line `run:` after a checkout and a setup action, naming no test, build, install or deploy) and could share a
  job, since GitHub bills each job at least a minute. It reads files only, so it's low confidence and gives a prompt to
  check the jobs' run times before merging them.
- `cigen analyze` has a `single-core-tests` rule (#496): a `run:` step whose test or build command is told to use one
  worker (jest `--runInBand` or `--maxWorkers=1`, vitest `--no-file-parallelism`, Playwright `--workers=1`, cargo
  `--test-threads=1`, `-j1` for make or cargo, pytest `-n 0` or `-p no:xdist`, go test `-p 1`) on a multi-core runner.
  It gives a prompt, not an edit, since some suites must run serially. The idea is Daniel Lockyer's.
- `cigen trace <run>` writes a GitHub Actions run's jobs and steps as a Chrome trace, to open in Perfetto or
  `chrome://tracing`: a track per job with its queue wait and its steps, and the critical path the run's end waited
  for, through the workflow's `needs`. It reads public repositories without a token; set `GH_TOKEN` for a private one.
- `cigen validate` warns about a job's include input that matches no file git tracks (code `input_matches_nothing`),
  since a misspelled input leaves the file the job reads out of its hash and the job skips when that file changes. A
  path names a tracked file of the same name when there is one (`/lit-localize.json`: did you mean
  `web/lit-localize.json`?); a glob is warned about only when its fixed folder doesn't exist.
- `cigen validate --strict` fails on any warning, for CI.
- `cigen validate` warns when a template's input exclude removes a file the job's own include names (code
  `template_exclude_removes_job_input`), naming the template, the exclude and one of the files: the job doesn't hash
  them, so it would skip when only they change.
- `cigen validate --base-dir <dir>` checks a config against another folder than the one that holds it: a config kept
  outside the repository it describes is checked with `cigen validate --config ../trial/cigen.yml --base-dir .`.
  Without it, such a config saw no files, so every exclude was said to remove nothing; `validate` now says so and gives
  that command (code `validate_base_dir`). The default is unchanged: the folder that holds the config, as for
  `generate`.
- `cigen validate` warns about a job that always runs under the planner and `needs` planned jobs it takes nothing from
  but their results, such as a required gate kept from before the conversion over `toJSON(needs)`: the planner runs
  every job a running job needs, so those jobs never skip (`needs_force_runs`). The warning says to list them in its
  `after`, or, for a gate that reads every need's results, to drop it and require `cigen_gate`. `cigen explain` on a
  planned job names the jobs that make it run on every commit.
- `cigen validate` warns about each vouched step (`vouched_step`), with its reason, what the vouch overrode and the
  later steps it makes run; `--strict` doesn't fail on it. `cigen generate` names the jobs that skip only on a vouch,
  and each later step a vouch makes run, as `cigen explain` does with the job's vouched steps. `cigen replay` counts
  them, and the warning for a job that always runs suggests a vouch for a step the strict reader refuses.

### Config

- `cigen validate` refuses what a job's `artifacts:` can't keep with its pass: an artifact's `retention` (the outputs expire with
  the pass), `artifacts:` in a config with a `pass_store`, and `artifacts:` on a matrix job (`invalid_artifacts`). Each
  error names the fix.
- `cigen validate` also refuses an `artifacts:` path outside the checkout (`~/`, absolute, `..`), in `.git`, empty, a
  glob, git pathspec magic (a leading `:`), or with a `.` or empty part, and a step's own upload named `cigen-outputs-...` (`invalid_artifacts`).
- A command's steps can hold `- modules:` (#436): cigen puts the command's steps into each job that uses it, its
  parameters filled in, with that job's modules where the marker is, rather than rendering it as a CircleCI command. A
  shared "delete, install, build" setup is one step in each job instead of three.
- A key in a job's `github:` block that GitHub doesn't allow on a job with steps is a config error,
  `unknown_github_job_key`, naming the job and the key (#536). Before, cigen passed it through and GitHub refused the
  whole workflow file, failing every job in it. A cigen key in the wrong block (`github: { checkout: ... }`) is told to
  move out to the job; any other key lists the keys GitHub allows, and says to open an issue on cigen if GitHub has
  added that one since.
- On GitHub Actions, a top-level service's `command` and `entrypoint` now pass through to its service container, each
  as a string (`command: server /data`); a list is refused, since GitHub takes only a string. Both are in the hash of
  every job that names the service, as on CircleCI.
- An include glob whose folder exists but that matches no file git tracks gets a note, code
  `input_glob_matches_nothing`, naming the job and the input (#519). `cigen validate` lists it and `cigen generate`
  prints it. It may be meant for files added later, so `validate --strict` doesn't fail on it.
- A `go` module (GitHub Actions; #448) installs Go at the version the project pins (`.go-version`, else the
  `toolchain` line, else the `go` line, of `go.work` or `go.mod`) with `actions/setup-go`, runs `go mod download`, and
  caches `GOMODCACHE` and `GOCACHE`, saved after the job's steps only under a trigger that runs its own ref's code. A
  Go line (`go 1.23`) is hashed as the newest release it takes in, from `go.dev/dl`, so a new release reruns the job.
  `go.mod`, `go.sum`, `go.work`, `go.work.sum` and those of the workspace's modules and local `replace` targets are
  inputs, read as the go command reads them (`replace(` without a space included), through tracked symbolic links,
  with `vendor/modules.txt` and the workspace file `GOWORK: ${{ github.workspace }}/<path>` names (in the job's `env:`
  or a `github:` block's). `GOWORK` set any other way (`off` and `auto` included, a step's `env:` unless it repeats the
  job's value), `GOWORK` in a job
  without the module, and `-modfile` on the go command line make the job run every time; a `path` that is a symbolic
  link is an error. A job with `toolchains: [go]` hashes no other toolchain's lockfiles. Earlier `go test` results in
  the build cache are expired (`go clean -testcache`, with `cache: false` too), so a test depending on what Go's test
  cache doesn't track runs again; `test_cache: true` replays them.
- `cigen validate` refuses an upload named `cigen-passes-…`, which the merge group's gate uses.
- A cigen `matrix:` takes `exclude` (#457): each entry drops every combination whose keys all have the values it gives,
  as GitHub's `strategy.matrix.exclude` does (by each value's text, exactly), so a test matrix minus one store on a newer database version is one job
  rather than two. The other combinations keep their names and hashes. An entry naming a key or value the matrix
  doesn't have, an empty entry, and an `exclude` that leaves nothing are errors. `include` isn't supported, and says
  so: list the entries instead. A matrix key whose value isn't a list now names the key, rather than "data did not
  match any variant of untagged enum JobMatrix". `exclude` and `include` are now reserved: neither can be a matrix
  key.
- The `services` module's Postgres password may hold symbols (#446): it's percent-encoded in `DATABASE_URL`
  (`Ab-12cd<34` as `Ab-12cd%3C34`) and set as written in `PGPASSWORD` and the container, rather than refused. The lines
  that set the services' variables use `printf` rather than `echo`, so a backslash survives a container job's `sh`.
- A `python` module (GitHub Actions; #310) installs Python at the version the project pins (`.python-version`, else
  `requires-python`), installs the dependencies with uv (`uv sync --locked`) or pip (`pip install -r`, every
  requirement pinned with `==`, the complete set as `pip-compile` writes it: it installs with `--no-deps` and runs
  `pip check`), and caches the downloads. A loose Python or uv version is hashed as the newest release
  it takes in, so a new release reruns the job.
- The `rust` module's `toolchain:` beside a `rust-toolchain.toml` is no longer an error (#447): that job installs the
  channel it names and sets `RUSTUP_TOOLCHAIN`, which rustup reads before the file, so a nightly `cargo fmt` job can
  sit beside a pinned stable. Its nightly is hashed by date, as any floating channel is.
- A template's `inputs` and its job's join when either is written as `{ include, exclude }`: the includes join, then
  the excludes, so a job that extends a template can leave files out, and a template's excludes apply to its jobs.
  Such a job was refused, with a message that didn't say which part was wrong (#436).
- `vouch` on a `uses:` step, a step that calls a command, a cache step or a `- modules:` step, inside `run:`'s mapping
  or anywhere else inside a step (a `with:`, an `env:`), or with an empty reason or one that isn't text, is an error
  naming the step, as is a misspelt key such as `vouches:` beside `run:`.

### GitHub Actions

- Module caches save only on `save_branch`, under a trigger that runs its own ref's code (#493). A repository's cache
  holds 10 GB, and pull requests that each changed a lockfile used to fill it with entries only they could restore,
  evicting the default branch's. Now a pull request or a merge group restores `save_branch`'s cache and saves nothing.
- The `node` module turns setup-node's own cache off, since it saves on every ref with no input to stop it, and caches
  the same folder with `actions/cache/restore` and `actions/cache/save`, keyed as setup-node keyed it (the OS, the
  architecture, the package manager and the lockfile), falling back to the newest cache for the same package manager.
- The `rust` module sets rust-cache's `save-if`. The `playwright` module's browser cache is restored before the install
  and saved after it, and its `.deb` cache saves only under a trusted trigger too.
- The `services` module's MySQL health check tries `mariadb-admin ping` before `mysqladmin ping`, so a `mysql`
  service with a MariaDB 11.0 or later image (`mysql: { image: 'mariadb:12.3' }`), which has no `mysqladmin`, gets
  healthy (#435).
- `planner: { checkout: sparse }` makes the planner (`cigen_plan`) check out only what it reads from disk: the config's
  folder, `.cigen/` and `.github/cigen/` with the root's files (`sparse-checkout`, cone mode), as a partial clone
  (`filter: blob:none`), unless the planned jobs share a `filter` of their own. cigen reads every other file it needs
  from git, fetching its blob with the run's token (`CIGEN_CHECKOUT_TOKEN: ${{ github.token }}` on the hash step), so
  the planner's hashes and plans are the same as a full checkout's, except that a local action using
  `$GITHUB_ACTION_PATH`, a step script through a link to a left-out folder, and a linked `.cigen` make their jobs
  always run. It's off by default: on a small repository the fetches cost more than the checkout saves. The jobs' own
  checkouts don't change.
- The `services` module's health checks turn durability off inside each service container once the server is ready,
  since GitHub's service containers take no command. MySQL's logs in as root with the password the container's
  `MARIADB_ROOT_PASSWORD` or `MYSQL_ROOT_PASSWORD` holds, so `MYSQL_RANDOM_ROOT_PASSWORD`,
  `MARIADB_RANDOM_ROOT_PASSWORD` and `MARIADB_ROOT_PASSWORD_HASH` are errors unless `durable: true`.

### CircleCI

- The ruby module on CircleCI keeps the file its gem cache's key reads (the Ruby, the OS release and Bundler's groups)
  under `/tmp/cigen/ruby`, out of the checkout, as on GitHub Actions, so a step that fails on an untracked or ignored
  file (an untracked-files check, `git status --ignored`) no longer finds `vendor/.cigen-ruby`. It's written to `/tmp`
  even when `TMPDIR` is elsewhere (a macOS executor), since that's where the key reads it. The file's contents are
  the same, so the gem cache's keys keep their values and saved gems still restore. **After upgrading, every job that
  uses the ruby module runs once,** on GitHub Actions too: a job's hash covers the steps its modules generate for each
  provider. That's the safe direction.
- A workflow's `triggers: { tags }` now renders on CircleCI, where it was an error. Every job of the workflow, its gate
  included, and the setup job get a tag filter, and the workflow runs for the tags its patterns take. A tag pipeline
  runs every job and records no pass: a pass on a branch says nothing about a release.
- A job whose `TMPDIR` isn't `/tmp` (a macOS executor, or a job's `environment:`) no longer fails at the gate's
  `persist_to_workspace` (#422). cigen's steps now write their state (hashes, passes, flags, the gate's markers, the
  cigen install) to the literal `/tmp`, which the cache, workspace and `checksum` paths that read it name, rather than
  under `$TMPDIR`. Hashes and cache keys don't change.
- The `services` module starts each service image with its durability settings as the image's `command`
  (Redis's as `redis-server --save '' --appendonly no`, since `cimg/redis` has no entrypoint).
- A top-level service's `entrypoint` and `command` are rendered on its image; they were dropped before.

### Docs

- The replay page explains why its default count and `--assume-fixed-images` can be far apart for jobs in images by
  tag, where the live planner's number falls between them, why an exact version tag still counts as a tag, and what
  pinning a digest changes.

## 0.3.0

### Upgrading

- Generated GitHub jobs no longer get the "Prepare Node runtime for actions" step, which ran only under `act`. If you
  run your workflows with `act` on job images without Node, set `act: { node: true }` at the top level to keep it. The
  step now installs only Node, no longer `protoc` (#34).
- Every action cigen writes is now pinned to a full commit SHA, with its release tag in a comment, and moved to its
  current release: `actions/checkout` v7.0.1, `actions/cache` (restore and save) v6.1.0, `actions/download-artifact`
  v8.0.2. They run on Node.js 24, so a self-hosted runner must be version 2.327.1 or newer. A job's hash now covers
  the pins its generated steps use, so every job runs once after upgrading.
- A simple job with skipping is about 140 bytes bigger, because each pin is a 40-character SHA with its tag in a
  comment: a workflow of such jobs now warns at about 174 jobs and fails at 193 (it was 183 and 204).
- Jobs that use an action from another repository by tag or branch (`uses: actions/setup-node@v4`, `@main`) get a new
  hash once on upgrading, since their hash now covers the commit the ref points to, and run once.
- **Action needed:** a job whose own steps run authenticated git against the remote after the checkout (a `git push` of
  tags or commits, fetching private submodules, a `git fetch` of other branches) now fails, because the generated
  checkout no longer leaves the job's `GITHUB_TOKEN` behind. Add `persist-credentials: true` to that job's `checkout:`
  block to keep it: `checkout: { persist-credentials: true }`.
- On CircleCI Server, set `circleci: { scheduled_pipeline_signal: pipeline.schedule.name }`. The setup job now reads
  `pipeline.trigger.type` by default to tell a scheduled pipeline apart, and Server doesn't define it. On a project
  connected through GitLab, set `scheduled_pipeline_signal: none`.
- `cigen generate` now removes the files it owns and no longer writes: a workflow in `.github/workflows/` or a
  `.circleci/config.yml` or `main.yml` whose header names this config, and a script in `.github/cigen/` that carries
  cigen's marker line. A file without cigen's mark is never removed, and nothing behind a symlink is. Generated
  CircleCI configs now start with the same header as GitHub workflows, so regenerating changes their first lines.
- A generated file's `# Source:` line names the config by its path from the output directory, resolved through
  symlinks, so a config generated into another directory (`--config app/.cigen --output .`) now writes
  `# Source: app/.cigen`, and one outside it `# Source: ../<path>`. Earlier versions wrote the bare file name
  (`# Source: .cigen`) for every config, so where several configs share one output directory, regenerate the other
  configs first (`cigen generate --config app/.cigen --output .`), then the root one: run first, the root config takes
  their workflows for its own and removes them, and a root `cigen generate --check` fails until they're regenerated.
- Jobs that use the `playwright` module get a new hash once on upgrading, since its version step's text changed, and run
  once. Linux browser and `.deb` cache keys don't change, so those caches still restore.
- On GitHub, the in-job skip key now names the runner's architecture (`job-skip-<os>-<arch>-<job>-<hash>`), so each job
  that checks its own pass in the job runs once after upgrading, without a pass under the new key.
- Jobs that use the `rust` module get a new hash once on upgrading, since the install step's text changed, and run once.

### Skipping

- An action from another repository named by a tag or branch is hashed by the commit the ref points to when the job
  is hashed, so moving the tag to new code reruns the job, and moving it back to code that passed skips again. That
  covers the job's steps, the steps of commands it uses, and the steps of local composite actions, however deep. An
  action pinned to a full commit SHA isn't looked up.
- Hash steps now make network requests: one git `ls-refs` request (not an API call) for each distinct `owner/repo@ref`,
  to the run's own server (`GITHUB_SERVER_URL`), 2 seconds each and 10 seconds of request time in all, with answers
  capped at 1 MB. Under the planner the plan resolves the refs and hands each job the commits it hashed
  (`CIGEN_ACTION_REFS`). The job's hash step checks them again, and a ref that moved since the plan, or can't be
  checked, makes the job run without recording a pass.
- `CIGEN_ACTIONS_TOKEN`, set in the workflow's `env:` from a secret, lets cigen read private and internal action
  repositories. It's sent to the run's own server only. `GITHUB_TOKEN` is never sent.
- A job runs every time, with a warning, when a ref can't be resolved:
  - no network;
  - a private action without `CIGEN_ACTIONS_TOKEN`;
  - a missing tag or branch;
  - a name that's both a tag and a branch;
  - a short SHA;
  - an action reached through GitHub Connect on GitHub Enterprise Server: pin those by commit SHA.
- A step's `uses: docker://image:tag` is hashed by the digest its tag points to, like a job's image.
- A job's `after:` lists jobs that must succeed first but give it nothing it uses: no outputs, artifacts, caches or
  workspace. They're generated and hashed like `needs`, but under the planner (`skip: planner`, and skipping CircleCI
  pipelines) a job that runs no longer makes a passed job in its `after` run too: a frontend build that needs its e2e
  tests and runs after the unit-test shards no longer reruns the shards when only the e2e tests changed. The commands
  `cigen generate` and `cigen validate`, and `cigen plan` for GitHub workflows, refuse an `after` job the dependent
  can be seen to take something from (`after_consumed`: a `needs.<job>` read; an artifact download or a cache
  restore that could find what it, or a job upstream of it, uploads or saves; the `cigen_install` job; or on CircleCI
  an attached workspace it persists), and say to move it to `needs`. On CircleCI, `generate` and `validate` also
  refuse an approval upstream of an `after` job that the dependent doesn't need itself (`after_approval`), which
  would be left out with it and let the dependent run unapproved; an approval in `after` itself still holds the job
  back. The command `cigen explain` lists `after` jobs apart from needs, the plan says why one skipped while its
  dependent ran, and `cigen replay` lets a job in a running job's `after` skip, and lists each job that ran for a job
  that needs it (`ran_for`) and each that skipped while a job with it in its `after` ran (`skipped_while`). A job
  the planner leaves out waits for `cigen_plan` as well, so it still runs when a job in its `after` is planned to
  skip.
- `always_run: true` on a job runs it on every push, even when nothing it hashes changed (#35). The job records no
  pass, and isn't hashed with the setting, so the jobs that need it still skip on theirs. Under the planner it runs
  the jobs it `needs` as well (put a job it takes nothing from in `after`). It's not GitHub's `always()`: a job it
  needs that fails still stops it.
- A step with `!` as an argument (`test ! -f x`, `[ ! -d x ]`, `find . ! -name x`) lets its job skip. cigen read every
  `!` as negating a command, refused it, and the job always ran; `!` still negates where a command starts.
  A `!` after `time` and its options (`time -p ! cmd`) negates the command after it, as bash reads it, and that
  command is checked like any other.
- A glob too big for cigen to check its letter case (over globset's size limit even on its own) is an error naming it,
  so it's never hashed unchecked. The error quotes the glob's first 80 characters and its length rather than all of it.
- The input case check (#301) is fast again on large repositories: each pattern is matched once, in one pass over the
  files for every pattern, the case-ignoring match runs only where it's needed, and `cigen generate` lists the files
  once. On 50,000 files and 100 globs, `cigen validate` takes 0.1 s instead of 0.7 s, and `cigen generate` 0.6 s instead
  of 2 s.
- `cigen validate` and `cigen generate` agree with `cigen hash` on what a job hashes when one of its globs has an
  escape (`d/\[k\].md`). Outside git, the case error sees ignored files too, since hashing reads them. Every refused glob
  of a job is named, as a problem of its own (once, however often the job lists it), a pair of files that differ only
  in case gets one warning, and `\!x.md` gets an error saying to write `/!x.md` (`docs/\!n.md` to write `docs/!n.md`,
  and `[\!a]` to write `[a!]`).
- An input glob that matches no files, but matches some in another case (`README.MD` when git has `README.md`) that none
  of the job's other inputs hash, is an error naming git's spelling, when the config loads and when the job hashes. A
  submodule named in another case counts too. Windows and macOS open the file in either case, so the job would have
  skipped when it changed. `['readme.md', 'README.md']` stays valid. `cigen generate` warns about files that differ only
  in case where an input matches one, and about an input that matches some files only ignoring case (`Split/**` with
  `split/two.rs`). Case is compared in ASCII only, as git does. (#301)
- An input glob that starts with `!` is an error, in `inputs`, `input_groups` and `unclaimed`. In gitignore it would
  exclude files, but in a list of inputs it matched nothing, so `['**', '!plugins/**']` silently hashed every file. Use
  `exclude` instead. (#346)
- On GitHub Actions, `cigen hash` and `cigen plan` check that the checkout left `$GITHUB_SHA` with no tracked file
  changed or hidden from git (`--assume-unchanged`, `--skip-worktree`). When it didn't, the hash is a value used once and the job runs, with a warning that says why, so a checkout
  that left another commit can't skip on that commit's pass. A planner whose checkout fails the check plans no job.
- A command's `<< parameters.x >>` is read with each value a call gives it, whatever the value: several words
  (`extra: ffmpeg libpam-dev`), an empty default, or shell syntax. Before, only a single plain word was put in, so a
  step such as `apt-get install -y base << parameters.extra >>` made its job always run even though every call gave
  a literal. An argument that holds a template itself (`<< pipeline.parameters.x >>`) is still a value cigen can't
  see.
- The skip reader puts a command's parameters in by calling the same single pass the GitHub provider fills them
  with, under CircleCI's rules on CircleCI. Before, it filled the text again after putting a value in, and read
  `\<<` as an escape on GitHub too, so a value that ended in a backslash, built a template, or filled
  `\<< parameters.x >>` inside quotes could hide a script the step runs: the job skipped when that script changed.
  On CircleCI, a value that builds a tag (`<` before `< parameters.x >>`) makes the job always run.
- Depot's runner labels name their platform, in `cigen generate`, the planner and `cigen replay`: `depot-windows-*` is
  Windows and `depot-macos-*` an Arm Mac (both used to count as Linux, so a Windows run could count as skippable), and
  `depot-ubuntu-*-arm` with a size (`-arm-16`) is Arm. A job's `image: depot-ubuntu-24.04` is now `runs-on`; it used
  to become a container image. A `depot-` label Depot doesn't document is a runner cigen can't resolve.
- A workflow with `skip: planner` and a `workflow_dispatch` trigger now declares the planner's `cigen_force` input
  (boolean, off by default) on that trigger, beside the workflow's own inputs. The planner always read it, but with the
  input undeclared, a manual run couldn't set it and actionlint rejected the workflow. A `cigen_force` the workflow
  declares itself is kept, and no workflow gains a trigger.
- A `}}` inside a string literal no longer ends a GitHub expression anywhere cigen reads them: a job's image and runner
  labels, replay's push conditions, and the `after` checks' `needs` reads and cache keys. Each used to stop at the
  first `}}`, so a read after one (`${{ format('{0}}}', needs.build.result) }}`) could go unseen.
- The checkout on `PATH` written another way (`$HOME/work/<repo>/<repo>`, `/home/runner//work/…`, a self-hosted
  runner's `_work`) makes the job always run, where it let a bare command name run a project script cigen doesn't
  hash. An absolute `PATH` entry must be under a system or home directory, never a `work` directory under a home
  directory or a `_work` directory.
- After a write to anything but GitHub's output files, a device or a log or report in the project (`.log`, `.txt`,
  `.md`, `.html` and a few more, outside `.git`, `.cargo` and the like), any command but one that runs nothing or a
  filter, or a command substitution, makes the job always run: a script, a `Makefile`, any config file, or a file in
  `$RUNNER_TEMP`, `/tmp` or the home directory could run a script cigen doesn't hash. A copy, link, move, download,
  extraction, in-place edit or git command that changes the work tree does the same, one into `.git` or `.cargo`
  makes the job always run outright, as does `git config` or `git -c` with a key that can run a program
  (`core.hooksPath`, an alias). A loop or function is read again with its writes known, since its next pass runs after
  them, and a write while a background command may still run makes the job always run.
- The write rules read the program a command runs whatever its spelling: by its path (`/bin/cp`), behind `env`, `sudo`,
  `nice`, `timeout` or `nohup`, or in the text of `sh -c` or a command substitution. `sort -o`, `uniq IN OUT` and an
  inline program (`sed`, `awk`, `perl -e`, `ruby -e`, `python -c`, `node -e`) count as writes, and a git option before
  the subcommand makes the job always run (`--git-dir`, `--work-tree`, `--exec-path`, `--namespace`), unless it is
  `-c`, `--no-pager` or one of a few others that change nothing. `>& file` and a write under `/dev/shm` count as
  writes. Text in `sh -c` or a command substitution is read word by word, so a program spelled `\cp`, run through
  `xargs` or a wrapper cigen doesn't list, or a substitution in a `for` list, is still missed.
  `git config` may also set `core.autocrlf` and `core.longpaths`, a `safe.directory` set to
  `"$GITHUB_WORKSPACE"` is read, and after a write to a log a command substitution or a background command no longer
  makes the job always run.
- A variable that makes a program run another one or load files (`RUSTC_WRAPPER`, `CC`, `CARGO_TARGET_<triple>_RUNNER`,
  `CARGO_HOME`, `LD_PRELOAD`, `RUSTFLAGS`, `GOFLAGS=-toolexec=…`, `NODE_OPTIONS` and others) set to anything but a
  program by name or a path outside the checkout, or any variable a program can read set to a script, module or
  library that may be in the checkout, in the step, in `$GITHUB_ENV` or in `env:`, makes the job always run.
  `RUSTC_WRAPPER=sccache` and `BUNDLE_PATH=$PWD/vendor/bundle` still let it skip.
- A step that sets `$GITHUB_WORKSPACE`, `$RUNNER_TEMP` or GitHub's output files, or uses the old `::add-path::` or
  `::set-env::` workflow commands, makes its job always run.
- When the planner fails, is cancelled, times out or never runs, `cigen_gate` warns that skipping was off for the run,
  with a `::warning::` annotation and a note in the run's summary. The plan skips no job, and the gate still passes or
  fails on the jobs' results alone, but a broken planner no longer goes unnoticed. On CircleCI, the setup job prints a
  warning when `cigen plan` fails and the pipeline continues with every job.
- `cigen_gate` fails when a job was skipped for no reason a skip may have, naming the job. Before, it took any skip as
  fine, so a job that a generated condition skipped by mistake left the gate green while it never ran. A job may skip
  when the plan skipped it, when its own `if` may be false (an `if` of status functions only, such as `always()` or
  `success() || failure()`, can't be), or when a job it needs skipped for such an `if` in the same run, unless its own
  `if` runs it past a skipped need (`always()`, `!cancelled()`, `!failure()`). A job whose `if` GitHub reads as written
  (a test report's `success() || failure()`, or a job with no planned job before it) may also skip after any job up its
  chain that skipped, as GitHub's `success()` reads them all, a job the plan skipped included. In a planned workflow, an
  `if` that hides a status function inside a comparison (`failure() == false`) is a config error; a skip behind a failed
  job fails the gate through the failure. The gate now needs `cigen_plan` too, to read the plans, and puts cigen on its
  runner for the new `cigen gate-check`, with or without a pass store: from the install job's artifact, or the release.
  If cigen can't be installed, the gate fails and says so, even when the runner already has another cigen on its `PATH`.
  The planner failing still never fails the gate, and explains the skip of a job after a planned one whose `if` reads
  it through GitHub's own `failure()` or `success()` (`!failure()`).
- A job that calls a reusable workflow, in a planned workflow with a `cigen_install` job, runs again when it follows a
  planned job. Its condition read the install job's result, which wasn't among its needs (it runs no steps, so it takes
  no cigen), and so it never ran, while the gate passed. It no longer counts the install job as a need.
- `cigen hash --cache` no longer reuses a file's digest when the file changed within the same second at the same size,
  as checking out another commit could (#394, a false skip). An entry now compares nanosecond modification time,
  change time and inode, and a file changed within a second of the run is never kept, so a change in the same tick
  as the hash can't hide behind an unchanged signature.
  The cache is written atomically and carries a format version: one that can't be read, from an older cigen or of
  another version is ignored (every file is hashed again) rather than failing the hash.
- GitHub only: the same rule for a downloader that checks its own pass in the job (#279, #280): it records only when
  the jobs it downloads from ran their steps, so an unchanged push skips it with them, and a run on an empty download
  records nothing. A job that uploads nothing doesn't count, nor does one that runs only on `failure()` or
  `cancelled()`. The gate writes no record step for a planned job it can never record.
- GitHub only: #273's fix, which never shipped in 0.2.x, left a planned downloader behind such a job never recording,
  so the next push ran it while that job skipped, and a plain download failed; it now records when that job ran. And
  the plan runs the jobs behind a job it leaves out for its own `if` (`always()`, not `failure()`) when a running job
  needs that job, so a downloader reached through one finds its artifact.
- GitHub only: a job with a download that may pass on nothing (`continue-on-error`, an `if`, a `pattern`...) records
  its pass only when each job it waits for that checks its own pass in the job (`skip: in_job`, or a job the planner
  leaves out) ran its steps (#273). So does an empty `name` (which downloads every artifact and passes on none), and a
  job with a command or a `parallel:` group, which may hold such a download. A download of a named artifact with none
  of those fails when it's missing, so it records as before. Such a job says so in a
  `cigen_ran` output. Before, it could find its pass, skip its steps and upload nothing, and a `continue-on-error`
  download let the downloader pass on nothing, so the next push skipped it. Under the planner the gate checks every
  such job the downloader waits for; a downloader checking its own pass in the job reads only the jobs it needs
  directly. Such a downloader behind a job it can't read (a GitHub matrix, or one it reaches only through another
  job) never records, and `GITHUB_ARTIFACT_FROM_SKIPPING_JOB` warns about it. Any action but a few that never upload
  (`actions/checkout`, `actions/cache`, `actions/setup-*`) counts as one that may upload.
- A job that waits for only some instances of a matrix job hashes just those: `test-amd64` reruns when `build-amd64`
  does, not when `build-arm64` does. This includes a job that `stage_prefix` points at its own stage's instances: its
  hash changes once on upgrading, and so do the hashes of the jobs downstream of it, which rerun once.
- A job whose stage comes from its matrix row (`matrix: [{ stage: post }]`), in a stage with `needs`, now hashes the
  jobs that stage waits for. Before, it hashed none of them, so it could skip when one of them changed. Its hash, and
  those of the jobs after it, change once on upgrading.
- A matrix runner written `${{ matrix.OS }}` or `${{ matrix['os'] }}`, or whose value is a list of labels, is resolved
  per entry too, as GitHub resolves it. A runner group named by an expression with no `labels:`
  (`group: ${{ vars.GROUP }}`) used to count as Linux: replay counted its runs as skipping and, with
  `cigen_install: { job }`, the job took the Linux build. It now counts as a runner cigen can't resolve, so with
  `inputs` under an install job it's a generate error. A matrix `exclude` or `include` now matches as GitHub's does,
  leaf by leaf and ignoring case, so replay no longer counts entries GitHub leaves out; an include that matches adds
  only its keys that aren't the matrix's own dimensions, and a key it adds in another case replaces the earlier one.
- A `matrix:` job is judged instance by instance, each with its entry's values in its steps, as it's generated.
  `cigen explain` and `cigen replay` no longer say that a job running `cargo +${{ matrix.toolchain }} test` or
  `cd ${{ matrix.dir }}` never skips, since each instance does skip in CI. An instance whose own directory cigen
  can't place still always runs, and replay no longer counts the job's other instances as always running because of
  it.
- `cigen validate`'s `job_never_skips` warning names the instances of a `matrix:` job that can't place a directory,
  when its other instances can skip.
- A job can hash only its own toolchains' lockfiles and pins, so a `yarn.lock` change no longer reruns a job that only
  runs `cargo`. List them on the job, `toolchains: [ruby, node]`: it then hashes the root lockfiles and pins of the
  listed toolchains, its modules' toolchains, and every toolchain whose command stands in its steps, the scripts they
  name or the `package.json` scripts it runs. You vouch for the list: cigen can't see what a program starts, so a job
  whose `bin/rails assets:precompile` runs `yarn` needs `toolchains: [ruby, node]`, or it skips when `yarn.lock`
  changes. Without the key a job hashes every toolchain's files, as before, and its hash doesn't change.
- `cigen explain <job>` lists each toolchain, whether the job hashes its files, and why.
- `cigen validate` warns for each job that can never skip, with the reason `cigen explain` gives and what to change
  (code `job_never_skips`): a step in a directory cigen can't place, a need that always runs, or a hash used once because
  the job depends on something cigen can't hash, such as a local action that runs a script through its action path.
  Every such value is named; a job that inherits one from a job it needs names that job. Jobs that never skip by design
  (no `inputs`, `always_run`, the `cigen_install` job) get no warning.
- `cigen replay` counts a job whose hash holds a value used once as always running (`always_runs: true`, with the
  reason), as CI does, in every mode: it ran on every commit, and replay used to report `always_runs: false`.
- `cigen generate` warns once for each job without `inputs` that a job with `inputs` needs (`no_inputs_need`), saying
  how many jobs it keeps from skipping. Give the needed job `inputs` to let them skip again.
- Under `skip: planner`, a job that runs GitHub's own matrix (`github: { strategy: { matrix } }`) is planned as one
  unit. The planner skips the whole job, with no runner for any entry, when every entry passed at the same inputs,
  needs and `strategy` block. The gate records that pass only when the job succeeded and, for a job with
  modules or action refs, every entry installed what its hash covered. When the job runs, each entry
  still skips its steps on its own pass. A matrix from an expression, one with `continue-on-error`, or one whose
  runner, container, image or services read `matrix` is still left out.
- Under `skip: planner`, a job behind a need whose `if` runs it after a failure (`always()`, `!cancelled()`) no longer
  runs when a job further back failed (#272). It ran, and the gate recorded its pass, so the next push with the same
  inputs skipped it. The workflow now gets a `cigen_behind_<need>` job for each such need. It waits for every job behind
  the need, runs only when one of them failed or was cancelled, and fails, so the job after the need skips, as GitHub's
  implicit `success()` would make it. On a green run it's skipped and takes no runner, and a failed planner still runs
  every job.
- `planner: { runs_on }`, at the top level or on a workflow, runs a `skip: planner` workflow's planner and gate on
  another runner than `ubuntu-latest`: one label, or the labels a self-hosted runner must all have. A planner on the
  free plan's shared hosted queue adds its wait to every run of a busy organization. The planner must be Linux: cigen
  refuses a label that names macOS or Windows anywhere (a case-insensitive or CRLF checkout can hold fewer files than a
  Linux job's, which could skip a changed job), an expression, a container image and a `planner:` no workflow uses, and
  the planner plans every job to run on a runner whose `RUNNER_OS` isn't Linux or whose workspace ignores case.
  Configs without it generate exactly as before.
- `cigen generate` warns (`GITHUB_ARTIFACT_FROM_SKIPPING_JOB`) when a job has an `actions/download-artifact` step and a
  job it needs, directly or through other jobs, checks its own pass in the job (`skip: in_job`, or a job the planner
  leaves out): when that job skips its steps it uploads nothing, and the download finds nothing. Let the planner plan
  it (`skip: planner`), which runs every job a running job needs. A download in a script (`gh run download`) goes
  unseen.
- A job whose runner cigen hashes as unresolved (an expression with no `runner_platform`, or a stated one reading
  `matrix`, `needs` or `env`) no longer skips on another architecture's pass: when its runner moves from x64 to arm64
  on the same OS (a repository variable changed from `ubuntu-24.04` to `ubuntu-24.04-arm`), it runs (#258). A planned
  job is hashed by the label its runner resolved to, so a move to another label already ran it. A label that both
  architectures serve (a self-hosted pool, `runner_platform: linux`) still shares one pass between them under the
  planner: name the architecture.
- A job whose GitHub `runs-on` is an expression cigen can't resolve, such as a repository variable with a fallback
  (`${{ fromJSON(vars.RUNNER || '"ubuntu-latest"') }}`), can state its platform with `runner_platform: linux-x64`
  (`linux`, `macos` or `windows`, optionally with `-x64` or `-arm64`). The planner then plans it, it can take
  `cigen_install`'s build, and replay counts it as skipping, as for a label naming that platform. Before, such a job ran
  on every commit, and so did every job it needs. Changing it reruns the job, and so does a runner the planner can
  evaluate (one reading `github`, `vars` or `inputs`) that resolves to another value. One that reads GitHub's `matrix`,
  `needs` or `env` leaves the job unplanned and is hashed as unresolved. A runner that reads `vars` is refused when a
  job whose hash covers it has a GitHub `environment`, whose variables replace the repository's. The job's first step
  fails it on a runner of another platform. On a job whose runner cigen can tell, or a container job stating another OS
  than Linux, it's an error. `cigen hash`, `cigen explain` and `cigen plan --github-hashes` take the resolved runner as
  `--runs-on <job>=<value>`.
- cigen keeps its runner state out of the checkout on GitHub Actions, so a step that walks the checkout (a formatter, an
  untracked-files check, `git status --ignored`) never sees it: pass markers go under `~/.cache/cigen/skip-cache/<job>`,
  and the file-hash cache and the cigen an install job builds under `$RUNNER_TEMP/cigen/`. **After upgrading, every
  job with `inputs` runs once:** the cache path is part of actions/cache's version, so pass markers saved by an older
  cigen no longer match. That's the safe direction.
- `cigen hash --cache` keys each file by its absolute path, so a cache file two checkouts share never gives one
  checkout's digest to a file of the other with the same path, size and mtime.
- A home cigen can't write (a container that runs as a user who doesn't own `/github/home`) warns and records nothing,
  so the job stays green and runs again next time, where the record step used to fail the job.
- With `cigen_install: { job }`, jobs run `.github/cigen/prepare.sh` to put the downloaded cigen on `PATH`, a shared
  file like `install.sh`, which `cigen generate` writes too.
- `pass_store: { s3 }` keeps `skip: planner` passes in an S3-compatible bucket you own (AWS S3, Cloudflare R2,
  MinIO), one object per pass under `<prefix><repository id>/`, so repositories sharing a bucket never read each
  other's. The planner reads with a read-only key in the repository's secrets (`CIGEN_S3_ACCESS_KEY_ID`,
  `CIGEN_S3_SECRET_ACCESS_KEY`), and needs no OIDC token. The gate names the environment holding the write key
  (`cigen-pass-write`, with `deployment: false`) and records only on a push to a trusted branch (the default branch,
  or `trusted_branches`), so a pull request never writes a pass `main` trusts. A pass is an object whose JSON names
  its own key. A bucket that's down, slow, failing or refusing, or a fork's pull request without keys, runs every job.
  Expire passes with a lifecycle rule: they expire 30 days after they were written, not after their last use.
- Under `act`, `cigen plan --github-decide` and `cigen record` read `ACT` without case, as the gate's
  `env.ACT != 'true'` does, and `cigen plan --github-decide` still refuses a malformed `--hash`.
- Under `act`, a GitHub workflow with a pass store no longer reads or records passes in it: `cigen plan --github-decide`
  reads none (every job runs), `cigen record` records nothing, and the gate's record step has `env.ACT != 'true'`. A
  pass from a local run could have skipped the job in CI.
- Under `skip: planner`, a job whose `if` calls `always()` or `!cancelled()` (never `failure()` or a bare
  `cancelled()`) and that downloads artifacts is now planned like any other job (#240). Its `if` is its own expression
  `&&` the plan, and the plan runs the jobs it downloads from whenever it runs, so its downloads find their artifacts.
  Before, the planner left it out and could skip the jobs it downloaded from.
- A job whose own `if` decides for itself (`always()`, `!cancelled()`, `failure()`) records no pass when a job it needs
  failed, was cancelled or skipped: it passed on a broken job's output, so the next run does its work again. The
  planner's gate records such a job only when every job it waits for, directly or not, passed in that run (a job that
  runs only on `failure()` or `cancelled()` may be skipped). In the job, such a job never records when another job
  whose `if` decides for itself is among the jobs it waits for.
- `GITHUB_ARTIFACT_FROM_SKIPPING_JOB` also warns about a `failure()` or bare `cancelled()` job that downloads from a
  job the planner plans, and about an `always()` or `!cancelled()` downloader the planner can't plan (no `inputs`),
  which makes the jobs it downloads from run on every commit.
- A job the planner didn't plan says why: `cigen hash --expect` given the planner's `unplanned-…` value prints a
  notice with the planner's reason (it couldn't hash the job, the config didn't load, the planner ran on a runner that isn't Linux, or its workspace is on a case-insensitive filesystem or couldn't be checked), where it printed a warning that called the difference a
  cigen bug or blamed a moved image tag.
- A script a step names is found from the directory the step runs in, not only the project root: its `working-directory`
  (a CircleCI run step's `working_directory`), GitHub's `defaults.run.working-directory`, or a `cd` earlier in the step
  (`cd tools && sh check.sh`, followed through several `cd`s and into directories the script creates, quotes read as the
  shell reads them, subshells, `pushd`, `popd` and `cd -` followed, a `cd` that may not run (after `&&`, in an `if`, or
  without errexit) leaving the script in both places, and backslashes as separators under PowerShell or cmd), with the
  workspace written as `${{ github.workspace }}`, `$GITHUB_WORKSPACE` or the CircleCI job's `working_directory`
  (`~/project`, `$HOME/project`, `/home/circleci/project`) counting as the root. Editing such a script used to leave the
  job skipping.
- A job with a working directory or `cd` target cigen can't place (a variable such as `$APP_DIR` or an expression, alone
  or after the workspace, a glob, a path that leaves the project, an absolute, home or temporary path, or more than 64
  directory changes in a step) now always runs, and `cigen generate` warns about it. So does a step whose script a small
  strict grammar can't read in full: it accepts plain commands, simple quotes, lists, pipes, `if`, subshells, `set -e`
  and its kin, and `cd`, `pushd` and `popd` with literal arguments, plus loops, `case`, groups, functions and the
  background when nothing inside moves, single quotes, POSIX escapes in double quotes, defaults that only read
  (`${NAME:-}`), and `echo NAME=value` into `$GITHUB_ENV` or `$BASH_ENV` with only runner directories expanded. A
  `${{ matrix.<key> }}` or a cigen command's `<< parameters.x >>` whose every value cigen knows (the matrix's lists, a
  parameter's default and each call's value, all plain words) is put in, and the step read once with each. A value cigen
  can't see (a variable, a command's output, a glob, or a `$` in text another program runs, such as `bash -c 'sh $0' x`)
  stands only where it can't name a script: an assignment, an output redirection, or the arguments of `echo`, `printf`,
  `test`, `true`, `exit`, `rm`, `mkdir`, `touch`, `tee` (not its target, but for GitHub's step summary and outputs),
  `cd` and their kin, and, quoted and as the value of a harmless option, of a short allow-list of programs whose
  arguments never name a script (`cargo build --target "$TARGET"`, `go test -run "$P"`, `rustup target add "$T"`,
  `curl -H "…"`, `docker login --password-stdin`, `git ls-files "$D"`; not unquoted, not as an option or positional
  argument, and not `cargo run`, `go run` or `--manifest-path "$X"`). `PATH` may gain only runner directories, in the
  step, through `$GITHUB_ENV` or `$BASH_ENV`, or as a `$GITHUB_PATH` line. Everything else (a here-doc, a carriage
  return, whitespace bash doesn't split on, `$[ ]`, such a value anywhere else, whatever runs it (`sh $S`,
  `cat $S | sh`, `awk -f $S`), a command substitution holding one, a command after a `|` that may run what it reads
  (anything but `cat`, `grep`, `head`, `tail`, `sort`, `uniq`, `wc`, `cut`, `tr`, `jq`, `xargs [-0] [-r] [-n N] rustfmt`
  and commands that run nothing, so `curl … | sh` always runs), a project directory on `PATH`, a program that runs what
  it's handed (`sort --compress-program`, `find -exec`, `run-parts`, `parallel`, `xargs sh`, behind a wrapper too), a
  function named like a command cigen trusts, arithmetic on a value cigen can't see (`[[ $S -eq 0 ]]`, `test -v`,
  `printf -v`, `declare -i`), a file the step writes and then runs (`echo … > gen.sh; sh gen.sh`, `dd of=`, `tee "$T"`),
  quotes, escapes, globs or braces in a shell's `-c` text, a template whose value cigen doesn't know, an expression in
  single quotes, `~+` or `~name`, `eval`, `source`, `alias`, `trap`, `shopt`, a command word that expands, another
  command's directory option, any other write to either file) makes the job always run, and a raw-text check for
  anything that could move can only refuse more. A `..` after a symbolic link in the checkout makes the job unhashable,
  so it runs. The warning shows each refused line as the step wrote it, with what to change for its reason. PowerShell
  and cmd scripts are placed only as one plain command; an unknown `shell:`, and `BASH_ENV`, `ENV` or a variable `cd`
  reads in an `env:` block, make the job always run. The steps modules add aren't read: every module parameter that
  reaches a step is checked as a plain value.
- The `playwright` module's apt clean-up runs `env $SUDO rm` and `env $SUDO chown`, so its job keeps skipping.
- With GitHub's `defaults.run.working-directory` on a job or workflow, cigen's own steps (installing cigen, hashing,
  the skip check, recording) start in the workspace root (`working-directory: ${{ github.workspace }}`). They started
  in the default directory, where they couldn't find the config, and the job failed.

### Install

- The [quick start](https://cigen.dev/docs/quick-start/), the [setup guide](https://cigen.dev/docs/setup/) and the
  README now say to commit `.github/cigen/`, the scripts the generated steps run, with the workflows.
- Each script `cigen generate` writes beside the workflows (`.github/cigen/install.sh`, `prepare.sh`, `record.sh`,
  `act-node.sh`) starts with `#!/bin/sh` and passes `shellcheck`, so a repository's shellcheck hook accepts them;
  exclude the generated files from formatters ([set up](https://cigen.dev/docs/setup/)).

### Commands

- `cigen replay` treats action refs like image tags. A job using an action by tag or branch counts as running on every
  commit, since no server keeps where a ref pointed in the past, unless `--assume-fixed-images` is given.
- `cigen analyze` reports the CI best practices a repository's GitHub workflows miss, cigen or not: cancelling
  superseded pull request runs, setup-action caching, pinned actions, job timeouts and service
  containers whose health check runs more than once a second for the whole job. Each finding
  has an id that survives moved lines and inserted steps, its evidence, the edits that fix it (with a diff), a prompt
  for an agent and a command to check the fix (`cigen analyze --finding <id>`). Every edit is checked before it's
  offered: the edited file must parse to the original with exactly that change, or the finding has only its prompt.
  `--format json` is for agents, `--fix <id>` and `--fix-safe` apply edits, and `.cigen/analyze-baseline.yml` with
  `--fail-on-new` reports only new findings.
- `cigen flags --out <dir>` reads the checked-out commit's flags for a CircleCI setup job.
- `cigen flags` writes `off` and `gated` lists, each ending with a `# end` line.
- `cigen plan --circleci-continue --flags-dir <dir>` leaves out the jobs waiting for a flag that isn't set. It refuses
  a flags directory it can't read whole, an `off` list naming a job that doesn't wait for a flag, and a `main.yml`
  older than `.cigen/` whose gated jobs aren't the ones the lists name.
- `cigen generate --check` writes nothing and exits 1 when a generated file is changed, missing or an orphan, printing
  a diff of each changed file and the `cigen generate` command that fixes them. A file checked out with CRLF line
  endings matches. With `--format json` it prints `{fresh, stale: [{path, kind, diff}], fix, warnings}`, and
  `generate --format json` now lists the files it removed in `removed`.
- New warning `symlink_not_followed`: `cigen generate` removes nothing in a symlinked `.github`, `.github/cigen`,
  `.github/workflows` or `.circleci`.
- `cigen validate` warns once for each lockfile a `rust`, `node` or `ruby` module would read and the project doesn't
  have, naming the jobs that use it (code `lockfile_missing`), and `cigen explain` gives the same note beside the
  lockfile's input line (`lockfile_notes` in its JSON). Without a lockfile the package manager picks the dependencies'
  versions when the job runs, so a dependency's new release changes no hash and a job that passed keeps skipping. The
  note says to commit the lockfile or rely on a scheduled run. Hashes and skips are unchanged.
- `cigen hash --job <matrix job>` without `--matrix` prints the job's unit hash. `--unit-output <name>` writes it from
  an entry's hash step, and `--expect-unit` compares it with the plan.
- `cigen replay` records a downloader's pass as the generated GitHub workflow does (#285): one whose download may pass
  on nothing records only when the jobs it downloads from ran their steps, and never behind one it can't read (a
  GitHub matrix). Before, replay took every run as recording, and counted skips CI never makes.
- `cigen replay` reads git's file list and submodule pins once per commit, not once per job: every instance of a
  matrix job, and each job's needs hashed again with it, listed every pattern over the same tree, so a large matrix ran
  `git ls-files` hundreds of times per commit (a 15-instance matrix over three commits: 7,157 git runs piping 3.7 GB,
  now 356 piping 14 MB). Each job's hash is unchanged.
- `cigen replay --format json` lists each commit's `hashes`: every run it hashed, with its hash at that commit. That's
  the hash `cigen hash` computes there unless the run has an image by tag (its own, a container's or a service's), an
  action by tag or branch, or a floating Rust channel or loose Node version: replay hashes those as it models them, not
  as a live `cigen hash` resolves them today.
- `cigen replay` models each workflow's own skip mode. In a `skip: planner` workflow a job that passed before counts as
  ran when a job that needs it runs, or one the planner leaves out needs it, as the planner runs it; before, replay
  counted it as skipped, as under `skip: in_job`. That holds for jobs in a subdirectory or a stage, and for a job
  replay leaves out for its `if:`, which the planner plans whatever that `if:` says about the push: replay takes such
  a job as never running, so never passing, and the planner runs it and its needs on every push. Replay estimates for
  planner workflows drop to match.

- `cigen replay` reads a job's `if:` as GitHub would on a push to the replayed branch, and counts a job whose condition
  holds on every push (`github.event_name != 'pull_request'`, `!github.event.pull_request.head.repo.fork`). Before, it
  left out every job with an `if:`. One that's false on a push, or that depends on what replay can't tell
  (`github.actor`, a job's outputs, `vars`), is still left out and listed with why. A cigen `matrix:` job's `if:` is
  read per instance, with the instance's values filled in.
- `cigen replay` says how far it has got on stderr, every 10 commits or every 30 seconds, with an estimate of the time
  left. `--records <file>` writes each commit's result as a JSON line as soon as it's replayed.
- Ctrl-C or SIGTERM still stops `cigen replay` between commits, and it now prints the report over the commits it
  finished (with `interrupted` in JSON) and exits with status 130. Before, it printed only an error.
- `cigen explain <job>` lists each setting the job's templates touched, where its value came from and the value it
  replaced (`templates` in JSON).
- `cigen plan` checks the working tree with git's repository variables cleared, so an inherited `GIT_DIR` (from a git
  hook) no longer makes it warn about another checkout's changes.

### Config

- `act: { node: true }` asks for a step that installs Node for actions under `act`, in each GitHub job whose actions
  need it (#34).
- `cigen validate` refuses `always_run` on a step or on a job without `inputs` (`misplaced_always_run`), and a list of
  branches, which isn't built yet.
- A workflow's `runs_on` (one runner label, or a list) is the GitHub runner of each of its jobs that names none of its
  own, in place of `ubuntu-latest`: a job with no `image:`, or a container image (which stays its container). A job
  with a runner label or an expression as its `image:`, or a `runs-on` in its `github:` block, keeps its own. The
  runner goes into the hash of each job that takes it, and only those, so changing it reruns them and no other job.
  Setting it at all reruns those jobs once, even to `ubuntu-latest`. A `runs_on` that looks like a container image,
  a macOS or Windows one that a container job takes (GitHub runs containers only on Linux), or one in a config
  without the GitHub provider is a config error (`invalid_workflow_runner`). On CircleCI it does nothing, with a
  `circleci_runs_on` warning. A `runs_on` can be an expression: each job that takes it states its platform with
  `runner_platform`, as a job does for its own expression `runs-on`.
- A container job whose runner is an expression (its own `runs-on`, or a workflow `runs_on`) may state
  `runner_platform`. Before, cigen took it as Linux on any architecture: it refused a stated platform, and the planner
  planned the job without hashing what the runner resolved to, so a move from an x64 runner to an arm64 one skipped it.
  Now, without `runner_platform`, the planner leaves it out, as it does any job on a runner it can't resolve. This
  covers a job's own `github: { container }` on an expression `runs-on` too: without `runner_platform` it leaves the
  plan (and so runs once), its generated scripts are written into the workflow instead of read from files, and with a
  `cigen_install` job and `inputs` it's a config error until it states `runner_platform`.
- Config errors name the exact key they're about (`workflows.ci.jobs.check.inputs`, `input_groups.core`), not the job
  or the file around it. The `{ include, exclude }` mapping's errors name an unknown key, and say to write a list when
  `include` or `exclude` is one string. `1:` is now an error too: it used to be read as `exclude`.
- `cigen validate` says when an exclude matches files only ignoring case (globs are case-sensitive, so it removes
  nothing), and no longer calls a job's exclude that overlaps its group's a typo. A `!` glob in `unclaimed` or
  `cigen hash --pattern` no longer suggests the `{ include, exclude }` form, which only inputs have.
- A job's `inputs` and an input group can be `{ include: [...], exclude: [...] }`: everything the includes match except
  what the excludes match, so `{ include: ['**'], exclude: ['plugins/**'] }` is the repository without its plugins, and
  a new directory is an input as soon as it exists. An exclude never removes a file a step names or a module adds, and a
  group's exclude applies only to that group. `cigen explain` shows what each exclude removed, and `cigen validate`
  warns about an exclude that removes nothing or covers a file the job derives. `inputs: [a]` and
  `inputs: { include: [a] }` hash alike. (#346)
- A job's `needs` (and `after`) can name one instance of a matrix job (`build-amd64`), and a matrix job's needs can read
  its own matrix (`needs: ['build-${{ matrix.arch }}']`), so each instance waits only for its pair. A value job names
  can't hold is cleaned as instance names are (`3.2` names `build-3_2`), and `after` can't name an instance the paired
  `needs` already wait for.
- A job whose id is also the name of another matrix job's instance is an error (`defined_twice`): a need on that name
  could mean either.
- On GitHub, the `kache` remote's `bucket`, `region`, `endpoint` and `prefix` can each be exactly `${{ vars.NAME }}`
  or `${{ secrets.NAME }}`, and `remote.access_key_secret` and `remote.secret_key_secret` name the secrets holding
  the keys, for a repository that already keeps them under other names. `manifest_key` (with `remote`) sets
  kache-action's `manifest-key`. On CircleCI they're errors. With a remote, kache-action's Actions cache is off, so an
  empty bucket (a secret's on a fork's pull request) never falls back to one cache key that every job shares.
- The `kache` module's `remote` shares compiles through an S3-compatible bucket (S3, R2, MinIO), with keys from the
  `KACHE_S3_ACCESS_KEY` and `KACHE_S3_SECRET_KEY` secrets. Only `save_branch` writes: on GitHub, the job names the
  `kache-write` environment (`write_environment`), whose secrets hold the write keys, only on a push to `save_branch`,
  so pull requests, schedules, `pull_request_target` and `workflow_run` get the repository's read-only keys. On
  CircleCI, every other branch reads only, and the bucket's policy is the only boundary. A fork's pull request gets
  no keys and compiles cold, and a change to the remote reruns the job. `save_branch` must be a branch name: a
  `refs/heads/` prefix is refused.
- A relative LTS version (`lts/-1`) is still refused, now with a message that names the line to write instead
  (`lts/iron`, or its major version).
- The node module accepts `.nvmrc` and `.node-version` side by side when they name the same Node (a leading `v`
  aside), and hashes both, so a change to either reruns the job. Two that disagree fail with a message naming the
  file to change. Before, any two were refused.
- The `playwright` module caches the browsers on macOS. Playwright keeps them in `~/Library/Caches/ms-playwright` there,
  which the cache never held, so every macOS run downloaded them again. The version step now links that directory to the
  cached `~/.cache/ms-playwright`, unless the runner has one already, and the OS part of the key is macOS's major and
  minor version, where it was the same on every macOS release.
- The `rust` module's install step checks that `rustc`, `cargo` and the tools of the components the job asked for
  run after installing. If the install or a check fails, as when the runner image already holds part of the toolchain
  ("detected conflict: 'bin/cargo-clippy'") or a tool is missing, it warns, uninstalls the toolchain and installs it
  once more. If that also fails, the step fails with "still isn't installed whole after a second attempt". When the
  uninstall fails, it removes only the toolchain's own directory.
- A `toolchain:` that starts with `.` is refused: rustup never names a toolchain that way.
- The `services` module takes `credentials: { username, password }` on a service, for an image in a private registry
  (#241). GitHub Actions gets the service's `credentials`, and CircleCI the image's `auth`. The password must name a
  secret: one `${{ }}` expression on GitHub, an environment variable (`$REGISTRY_PASSWORD`) on CircleCI. Credentials
  aren't in the job's hash, so changing or adding them doesn't rerun it.
- The `services` module's services belong to their job: two jobs, or the entries of a `matrix:` given a matrix value as
  the version (`postgres: '${{ matrix.postgres }}'`), each run their own image under the same name. It was an error
  that blamed "another job's module".
- The `services` module's services take `port: default` (the service's own port on a GitHub runner, such as
  `6379:6379`, not a free one) and `variables: false` (none of that service's connection variables), for a suite that
  connects to `localhost:6379` itself or picks a Redis database per test worker unless `REDIS_URL` is set.
- A job that uses the `services` module runs once more after upgrading: its hash now covers each service's `port` and
  `variables` settings. A top-level service name may not hold an `@`, which cigen keeps for a module's service that
  belongs to one job.
- Docs: without `POSTGRES_DB`, `DATABASE_URL` names the `postgres` database, which `db:drop` can't drop, and an app
  config that passes its own password overrides `PGPASSWORD`.
- Job templates: settings several jobs share, defined under the top-level `templates:` or in
  `.cigen/templates/<name>.yml`, which a job takes with `extends: [<name>, ...]`. Maps (`env`, `github`, `circleci`,
  `checkout`) merge by key, plain values are replaced, `inputs`, `services` and `after` are joined, and `modules` and
  `artifacts` may be set in one place only. A job is hashed as merged, so changing a template reruns exactly the jobs
  that extend it. A key a job leaves empty keeps its templates' entries. A template no job extends is an
  `unused_template` warning. `schemas/v1/template.schema.json` describes a `.cigen/templates/<name>.yml`.
- An entry left empty in a job's or a template's `github`, `circleci` or `checkout` (`github: { timeout-minutes: }`)
  is an error (`invalid_value` in a job, `invalid_template` in a template), as an empty `env` entry is. It became
  `null` in the generated config (or, for `if:`, failed to generate), and after `extends` it silently replaced a
  template's value. The schemas refuse it too.
- An empty `image`, `runner_platform`, `always_run` or `skip` in a template, or in a job that extends one, is an error:
  a bare `skip:` cleared a template's `skip: in_job` and put the job back under the planner.
- An `extends` naming an undefined template suggests where to define it in the config's layout (the top-level
  `templates:` of a single file, whatever its name, or `templates/` in the config's directory), and one naming a
  template refused for its own errors says so instead of calling it undefined.
- `template.schema.json` refuses a null `image`, `runner_platform`, `always_run` or `skip`, as the loader does.
- `triggers: { pull_requests: [...] }` gives GitHub's `merge_group` the same base branches, so a merge queue into
  another branch no longer runs the workflow.
- The `gate_without_pull_requests` warning names each provider's gate (`cigen_gate_<workflow>` when the provider has
  several workflows), and on CircleCI leaves out a workflow whose `pushes` is `'**'`, which runs on a pull request's
  branch anyway.
- A workflow's `triggers:` says what starts it (`pushes`, `tags`, `pull_requests`, `schedules` and `manual`), with
  GitHub's filter patterns, `!` exclusions in order included. On GitHub Actions it becomes the workflow's `on:`;
  setting `on:` in the workflow's `github:` block as well is an error, and so is a pattern or cron that isn't valid
  (`invalid_triggers`). CircleCI doesn't render it yet, so a config that generates CircleCI with it is an error.
  `cigen validate` and `cigen generate` warn when a `skip: planner` workflow's triggers leave out pull requests, since
  its `cigen_gate` check would then never report on one (#36).

### GitHub Actions

- A job's hash covers the pins of the actions its generated steps use. A cigen release reruns every job anyway (each
  hash covers cigen's version), but between two builds of the same version, such as cigen built from source, a moved
  pin reruns only the jobs that use it (the checkout is in every job).
- Every checkout cigen generates (each job's, and the planner's) sets `persist-credentials: false` unless the job's
  `checkout:` sets it, so the job's `GITHUB_TOKEN` is no longer left in `.git/config` for every later step, and
  security linters such as zizmor no longer flag the generated workflows (`artipacked`). A job's hash reads its config
  and cigen's version, not the generated steps, so no job reruns for this beyond the release's own new hashes.
- `cigen generate` refuses an `if:`, on a step or a job, with text outside its `${{ }}`, such as
  `${{ a }} && ${{ b }}` or `success() || ${{ y }}`. GitHub reads such a condition as a non-empty string, which is
  always true, so the step or job ran even when cigen meant to skip it. Write the whole condition in one `${{ }}`, or
  with none.

### CircleCI

- `pass_store: { url }` works on CircleCI: the setup job looks every planned job up in the HTTP pass-record store in
  one request with the pipeline's OpenID Connect token, and `cigen_gate` records the jobs that passed. Only a pipeline
  whose checkout and config both come from the default branch writes the passes every branch reads, so a branch can no
  longer make `main` skip. A job rerun with SSH hands on no pass for the gate to record, though someone working in
  such a rerun on `main` could still plant one, as they could save one to the cache. Every way the store or the token can fail runs the jobs. S3 buckets aren't supported on
  CircleCI yet.
- A job whose id holds a space or another character the shell reads (`x y`, from `jobs/x y.yml`, which runs as
  `x_y`) skips again. Its id wasn't quoted in the setup job's `cigen plan --job` or in `cigen hash --job`, so they
  failed with "unexpected argument": the plan fell back to running every job, and the job's pass was never recorded.
- A CircleCI scheduled pipeline never skips either: its setup job continues with every job, and their passes record as
  usual. It tells a schedule apart by `pipeline.trigger.type` (CircleCI Cloud); set
  `circleci: { scheduled_pipeline_signal: pipeline.schedule.name }` on CircleCI Server, or `none` on a project
  connected through GitLab, which defines neither value, so its scheduled pipelines still skip jobs that passed.
- A job on a Windows executor (a `windows.*` resource class, a Windows `machine` image, or the `circleci/windows`
  orb's executors), or one whose executor, resource class or image is a pipeline parameter, no longer gets a skip
  flow, and neither do the jobs that need it (#300). CircleCI hashes jobs in its Linux setup job, whose checkout has LF
  text, while a Windows job checks out CRLF, so a change that only changed line endings there skipped it. Its
  generated steps were also POSIX shell, which a Windows executor runs in PowerShell. `cigen generate` warns about
  each such job (`circleci_windows_executor`).
- Commit flags: `flags: { run_all: { subject: '[run all]', effect: rerun }, extra: { subject: '[extra]' } }` and a job's
  `run_if_flag`. The setup job reads the first line of the commit's message with `cigen flags` (never through the shell
  or a `<< >>` value): a set flag runs the jobs waiting for it, and `effect: rerun` runs every job again (except those
  waiting for another flag) and still records its pass. A flag can't make a job skip. A pull request from a fork
  ignores flags unless one says `forks: true`. A job waiting for a flag runs only when the flag was read and set: if
  `cigen flags` fails, or the plan fails after a flag switched jobs on, the other jobs run from `.circleci/ungated.yml`,
  and the setup job and `cigen_gate` fail, saying so. Generated files older than `.cigen/` stop the setup job before
  any job runs, saying to run `cigen generate` and push. Without `.circleci/ungated.yml` only part of that drift is
  caught: a job removed from `.cigen/` or taken off its flag still runs from the old `main.yml`, though a job `.cigen/`
  gates never does.
- The `playwright` module works on CircleCI. It caches the browsers and, with `deb_cache`, the system packages' `.deb`
  files, as on GitHub. Each branch saves both caches under its own name and restores its own, then `save_branch`'s,
  never another feature branch's. A job's hash is the same on both providers, so a new Playwright in the lockfile
  reruns it on either.
- A top-level service's `credentials` become the image's `auth`. They were dropped before. They're checked as the
  module's are, on both providers: only `username` and `password`, and a password that names a secret.
- `triggers: { schedules }` works on CircleCI: a scheduled pipeline runs the workflows whose schedules it matches, told
  apart by `circleci: { scheduled_pipeline_signal }`. With `pipeline.schedule.name`, a schedule runs the workflows that
  list its name; with `pipeline.trigger.type` (the default), every scheduled pipeline runs every workflow with
  schedules, so workflows that list different names are an error; with `none`, `schedules` is an error. A workflow
  with `triggers:` and no `schedules` no longer runs in a scheduled pipeline on a branch its `pushes` take. Add the
  schedule in the project's settings under the same name (#36). An unknown
  `scheduled_pipeline_signal`, and under `pipeline.schedule.name` a schedule name with `<<`, `>>` or a quote, are
  errors for a workflow with `schedules`. A workflow no push starts (only `schedules` or `manual`) no longer gets the
  `gate_without_pull_requests` warning.
- A workflow's `triggers:` works on CircleCI: `pushes` (GitHub's filter patterns, in order) and `manual` decide which
  pipelines run the continued workflow, as its `when:`, and `pull_requests` runs it on every branch, since a CircleCI
  pipeline knows no base branch (base branches are a warning). `manual: true` declares the boolean pipeline parameter
  `run_<workflow>`, which runs the workflow on any branch. `tags` are an error on CircleCI for now. A
  workflow whose triggers leave out pull requests gets a warning: its `cigen_gate` never reports on a pull request's
  branch (#36).

### Docs

- An exclude with no `/`, or only a trailing one, matches at any depth, as an include does: `exclude: ['docs']` also
  drops `src/app/docs/helper.rb`. The docs now say so, and recommend `/docs` or `docs/**`.
- Blog posts, comparisons and case studies on [cigen.dev](https://cigen.dev) are served as Markdown too (add `.md` to
  a page's address), as docs pages already were, and `/llms.txt` lists them. The docs build now fails when a page has
  no Markdown copy.
- The `node` module's docs say how a cigen `matrix:` job gives each instance its own Node, with
  `version: '${{ matrix.node }}'` resolved per instance, and that a GitHub `strategy` matrix value is refused.

## 0.2.2

### GitHub Actions

- A container job (a job with `image:`) no longer fails at its "Compute source hash" step with
  `set: Illegal option -o pipefail`. The step has no `shell:`, so it runs under the image's `sh` unless the workflow
  sets `defaults.run.shell`, and 0.2.0 and 0.2.1 started it with `set -euo pipefail`. A dash older than Debian's
  0.5.12-7 refuses that, so a container job on an image based on Debian bookworm or Ubuntu 22.04 or 24.04 (`node:20`,
  `ruby:3.3`, `python:3.12-bookworm`, `ubuntu:24.04`) failed before it ran anything. Images on Debian trixie
  (`rust:latest`), Alpine and images whose `sh` is bash weren't affected. The step now starts with `set -eu`. Regenerate
  the workflow to get the fix: only that line changes, and no job's hash does.
  ([#345](https://github.com/DocSpring/cigen/issues/345))

## 0.2.1

### Upgrading

- Under the planner (`skip: planner`, and every skipping CircleCI pipeline), a job hashes the Rust manifest its plan
  resolved for each floating channel instead of fetching it: a runner that can't reach `static.rust-lang.org` now skips,
  and a release while the run waits no longer makes the job's hash differ from its plan. Before recording a pass, a
  module job now runs `cigen check-toolchains`, and records nothing if rustup installed a different manifest from the one
  its hash covered, or if the toolchains file names another job hash. A CircleCI job with `parallelism` checks every
  container's toolchains. Regenerate the CI config to get both: the hash and record steps change, the hashes don't.
- The `node` module fails generation when a dependency spec, patch or override names a path outside the project
  (`file:/opt/lib`, `link:~/lib`, `C:/lib`): cigen can't hash it. Move it into the project. A bare spec is a path when
  it starts with `.`, `/`, `~/` or a drive, as npm reads it: a tilde range (`~1.2.3`) stays a registry range, and
  `.lib/pkg` is a local package whose files rerun the job.
- A job that uses the `rust` module with a floating toolchain (`stable`, the default, or `beta`, `nightly`, `1.80`) now
  hashes what that channel points to, so its hash changes once on upgrading and again with each Rust release.
- A job whose `node` module has a loose Node version (`22`, `lts/*`, an `engines.node` range) on GitHub now hashes the
  newest release it takes in, so its hash changes once on upgrading and again with each matching Node release.
- On CircleCI the `node` module needs the job's image tagged with an exact version the pin takes in
  (`cimg/node:22.12.0`): a moving tag (`cimg/node:22`, `node:lts`) fails generation, since the job would keep skipping
  on a Node it never ran on. A digest-pinned image only has to match.
- The `rust` module refuses a `rust-toolchain.toml` (or `rust-toolchain`) that names no `channel`: rustup would use the
  runner's default toolchain, which moves. Add `channel = "stable"` (or a version) under `[toolchain]`.
- Every job that uses a module gets a new hash once, on any provider: the modules digest a generated config passes to
  `cigen hash` now covers only the steps the modules generate, not their parameters, so it changes, with a warning to
  regenerate, only when regenerating would change the CI config. Editing `.nvmrc` no longer warns.
- In a config with the `github` provider, a job that uses a module gets a new hash once more, whichever provider it
  runs on, because a job's hash covers its modules' steps for every provider the config names: the run steps modules
  add on GitHub now say `shell: bash` (except in a container job), and the `node` module's `setup-node` now reads the
  release the hash step resolved.
- A job that runs in or beside a container image named by a tag (`rust:latest`, `postgres:17`) now hashes the digest
  the tag points to, so its hash changes once on upgrading and again each time the tag moves to a new image. Its hash
  step needs to reach the image's registry: a private image, or a runner with no network, runs the job every time,
  with a warning. Pin such an image by digest to let its job skip.
- A job in a workflow stage that needs another stage now hashes that stage's jobs, as the generated CI already made it
  need them: before, its hash and skip flow read only the `needs:` it wrote, so a change to an earlier stage's job left
  it skipping on a stale result, in CI and in `cigen replay`. Such a job, and every job that needs it, directly or
  further down, gets a new hash once. A job whose stage-needed jobs include one without `inputs` now loses its skip
  flow and runs on every commit, as a job that names such a need itself already did.

### Skipping

- A step that uses an action from its own repository with GitHub's self-repository form, `uses: $/path`, now hashes the
  action's files, as `uses: ./path` already did: before, editing such an action could skip the job. Both forms also hash
  what the action's `action.yml` uses in turn (nested local actions and the files its steps name) and the symbolic links
  in its directory, by what they reach. These make the job run every time, with a warning: a `uses:` cigen can't place
  (a directory that isn't there, a path that leaves the project, `$/` with a ref, a form it doesn't know), a link out of
  the repository or a dangling one, a JavaScript or Docker action's script or Dockerfile outside its directory, any use
  of the action path but a literal file under it, in the `action.yml` or any file of the action (the path on its own, as
  in `cd "$GITHUB_ACTION_PATH"`, a directory under it, another spelling of it, anything more in the same word, or a
  `..`, `dirname`, a `%` or `#` expansion or an input anywhere in the action), a file of the action that finds its
  own place (`$0`, `${0…}`, `BASH_SOURCE`, `BASH_ARGV0`) or holds a `..` path, and any file of the action that isn't a
  UTF-8 shell script or a `Dockerfile` (Python, JavaScript, Ruby, PowerShell, a binary): a local action hashes only
  when it's YAML and shell. A literal file under the action path counts only where a shell runs it (the command itself
  with a `sh` or `bash` shebang, or after `sh`, `bash`, `source` or `.`), only composite and Docker actions hash (a
  Docker `entrypoint` only as `sh` or `bash`), and `caller`, `declare -F`, `/proc/` and `ps` count as finding a file's
  own place. `uses: ./` now resolves from the
  repository's root, as GitHub does, for a project in a subdirectory too. Paths a step computes at run time without
  naming the action path, and absolute workspace paths, aren't followed (known problem 41).

- A job that needs a job without `inputs`, directly or through other jobs, now always runs, on GitHub, on CircleCI and in
  `cigen replay`: the needed job runs on every commit, so what it hands on can change while the dependent's own hash
  stays the same, and the dependent used to skip on a stale result. Under `skip: in_job` it gets no skip flow, and
  the planner runs it with a reason that names the job without inputs. A need on the `cigen_install` job doesn't count, nor
  does a CircleCI approval job, which the rule looks through to the jobs before it.
  Give the needed job `inputs` to let both skip again.

- A job whose `checkout:` (or an `actions/checkout` step in its steps, its name in any case) sets `ref`, `path`, `repository`,
  `github-server-url`, `sparse-checkout`, `submodules` or an option cigen doesn't know, or sets an option that may change
  its files from an expression, now always runs, and so does every job that needs it. Its hash read the ref's files, or
  not all of this commit's files, so a commit that changed the job, or only moved a submodule's pin, could skip on an
  old pass, under `skip: in_job` as well as the planner. `cigen explain` says such a job never skips.
- Under `skip: planner`, a job's `checkout:` options keep it out of the plan only when the planner can't stand in for
  its checkout. `persist-credentials`, `token`, the `ssh-*` options and the defaults written out (a positive
  `fetch-depth`, `fetch-tags: false`, `clean: true`) no longer make it run on every commit. `lfs` and
  `filter` are shared by the planner's own checkout when every planned job sets the same literal values. `ref`,
  `sparse-checkout`, `fetch-depth: 0`, `fetch-tags: true`, `clean: false`, `github-server-url` and a shared option set
  from an expression still leave a job out, with a reason for each. When the planner can plan none of a workflow's
  jobs, `cigen generate` and `cigen validate` warn (`nothing_planned`) and give each job's reason.
- A job's container images resolve to digests when it hashes: its `image:`, a `github:` block's `container` and
  `services`, a `circleci:` block's `docker` images and the `services` module's images. cigen asks each image's
  registry which digest a tag points to now (an anonymous manifest `HEAD`, which Docker Hub doesn't count as a pull),
  so a new image under the same tag reruns the job (known problem 1). An image pinned by digest isn't looked up. An
  image from `${{ matrix.<key> }}` is filled in from the job's matrix entry, and one from a CircleCI pipeline value
  (`postgres:<< pipeline.parameters.pg >>`) from the value the job uses; any other expression runs the job every
  time. `cigen replay` counts a job with an image tag as running on every commit, since no registry keeps a tag's
  past digests; `--assume-fixed-images` gives the upper bound. See
  [Skipping: moving image tags](https://cigen.dev/docs/skipping/#moving-image-tags).
- A runner named by a nested matrix key (`runs-on: ${{ matrix.platform.runs-on }}`) is resolved per entry, in
  `cigen generate` and `cigen replay`, as `${{ matrix.os }}` already was. In `cigen replay` a run whose runner cigen
  can't resolve (any other expression) now always runs, under the release install too; it used to count as able to
  skip.

- In a `skip: planner` workflow on GitHub, the planner leaves a job on a Windows runner (or on a runner cigen can't
  resolve, which might be Windows) out, and the job checks its own pass, as a `skip: in_job` job does (#45). GitHub's
  Windows runners check text files out with CRLF, so the planner, hashing LF text on Linux, never matched the job's
  hash: the job would never have skipped, and warned "cigen hash differs from the plan" on every run. As for any job
  the planner leaves out, every job a Windows job needs now runs on every commit: a Linux build job that feeds a
  Windows test job never skips under the planner (give it `skip: in_job` to let it check its own pass).

- The generated install step installs cigen's Windows build under Git Bash, MSYS2's 64-bit shells (`UCRT64`,
  `CLANG64`, `CLANGARM64`) or Cygwin: Arm when `uname -s` ends in `-ARM64` (Git Bash runs as x64 there) or names
  `CLANGARM64`, x64 otherwise (#45). It reads the archive from stdin for `sha256sum` and extracts it from inside its
  directory, so a `RUNNER_TEMP` such as `D:\a\_temp` works.

- The install step's checksum check fails when the `.sha256` file is empty or isn't 64 characters long. Before, an
  empty `.sha256` matched a sha tool that printed nothing.

- With `cigen_install: { job: ... }` on GitHub, a job on another OS or architecture than the install job (Windows,
  macOS or an Arm runner, when it builds on Linux x64; each entry of a matrix that picks the runner counts), or whose
  runner is an expression cigen can't resolve, no longer waits for the install job or downloads its `cigen-bin`
  artifact, which it couldn't run (#45). It starts at once. Giving such a job `inputs` is a generate error, since its
  hash step would run that build: run it on every commit, or remove `cigen_install` so every job installs the cigen
  release for its own runner. When cigen can't tell the install job's own platform, only Linux jobs may have `inputs`.

- On Windows, a file's path is matched and hashed with `/`, as git writes it, so a file listed by a directory walk
  outside git matches the same globs and hashes the same as one from `git ls-files` (#45). Nothing changes on Linux
  or macOS, except that `cigen explain` now shows a file named `a\b` as `a\b` where it showed `a/b`. A `\` in an
  `inputs` glob or input group is an error unless it escapes a glob character in a glob that matches files (`\\` is
  always refused): `docs\guide` or `src\*.rs` silently matched nothing, since `\` escapes the next character, so
  editing those files never reran the job. cigen looks for its provider plugins with the platform's executable suffix,
  `cigen-provider-github.exe` on Windows.

- `pass_store: { url, generation }` keeps a `skip: planner` workflow's passes in an HTTP pass-record store instead of
  the GitHub Actions cache: the planner looks every job up in one request and the gate records the jobs that passed
  (`cigen record`), both signed in with the run's OIDC token, so the store decides each pass's scope and a pull request
  can't make `main` skip. Every store failure runs the job, and a failed record never fails the gate. New commands:
  `cigen plan --github-decide --store-url` and `cigen record`. Configs without `pass_store` generate exactly as before.
- `skip: planner` on a GitHub workflow decides which jobs run before any starts: a `cigen_plan` job hashes every
  planned job and looks its pass up, a job whose pass exists gets no runner at all, and a `cigen_gate` job, the one
  check to require, fails when any job failed or was cancelled and records the passes. A planner that fails runs every
  job. With several planned workflows, each gate is `cigen_gate_<workflow>`. Jobs without inputs, with a GitHub matrix
  or whose `if` calls `failure()`, `always()` or `cancelled()` aren't planned; the first two make every job they need
  run. See [Skipping: the planner](https://cigen.dev/docs/skipping/#the-planner).
- `cigen plan`, run locally with none of a CI planner's options, prints what the GitHub planner would do with each job:
  its hash and the key the planner looks up, which jobs that need it would make it run, or why it runs anyway. It reads
  no pass store, so it never says a job skips. `--workflow` picks one workflow and `--format json` prints it as data.
  It warns when its keys may not be CI's: outside a git repository, or with tracked files edited or deleted since the
  last commit.
  See [`cigen plan`: locally](https://cigen.dev/docs/cli/#locally).
- Every run step cigen generates on GitHub, and every run step a module adds there, says `shell: bash`. GitHub runs a
  step without one with PowerShell on Windows runners; this is the first step towards skipping there (#45), which still
  needs a Windows release. A job with a `container:` is the exception: its steps say no `shell:`, so they run with `sh`
  in the container as before, and an image without bash (alpine, busybox) keeps working.
- The `node` module hashes the files `package.json` and `pnpm-workspace.yaml` point the install at, wherever they are
  in the project: pnpm's `patchedDependencies`, Yarn's `patch:` paths, `file:` tarballs and directories, a `link:` or
  `portal:` package's `package.json`, and Yarn's `exec:` scripts, followed into each local package's own manifest.
  Before, a patch outside `patches/` or a vendored tarball changed without rerunning the job. A referenced file git
  doesn't track (gitignored or missing), or a reference cigen can't read, makes the job run every time, with a warning.
- A floating Rust channel is resolved when a job is hashed: `cigen hash` fetches the channel's current manifest checksum
  from `static.rust-lang.org`, so a new release reruns the jobs that use it instead of letting them skip. If the fetch
  fails, the job runs. `cigen explain` shows what each channel resolved to.
- A loose Node version in the `node` module is resolved on GitHub too, from `nodejs.org/dist/index.json`
  (`CIGEN_NODE_DIST_URL` for a mirror): a new Node release that the version takes in reruns the jobs that use it. If
  the index can't be fetched, or no release satisfies the version, the job runs with a warning. Replay resolves it as
  of each commit's date. `actions/setup-node` installs the release the hash step resolved (from nodejs.org when its own
  manifest doesn't list it yet), and a planned job installs the release its plan hashed, so a job runs on the Node its
  hash names. When the version couldn't be resolved, setup-node gets it as written, with `check-latest: true`.
  With a version file, setup-node gets `node-version-file` only then, so it no longer warns that it got both, and
  always gets `check-latest: true`, since the file can hold a loose version by the time the job runs.
- With a toolchain file, the `rust` module's install step also runs `rustup update` on the file's channel:
  `rustup toolchain install` kept an older `stable` the runner image already had, so the job built with a release older
  than the one its hash covered.
- A scheduled run (`on: schedule`) never skips, and still records its pass.
- `cigen replay` counts a job or matrix entry on Windows as skipping like any other, now that the install step installs
  cigen's Windows build (#45), when the release it models has one (from 0.2.1; `CIGEN_REPLAY_VERSION` picks the
  release, replay's own by default). With `cigen_install: { job }`, a run on another OS or architecture than the
  install job (or on a runner cigen can't resolve) always runs, as does every run but a Linux one when cigen can't tell
  the install job's platform, and the notes say why.
- `cigen replay` resolves floating channels as of each commit's date. `--no-resolve` treats them as never changing, for
  offline use, and says that overstates skips.
- CircleCI jobs skip when their inputs already passed. The generated setup workflow installs cigen, looks up each job's
  pass in the CircleCI cache (on its own branch, then `main`) and continues the pipeline without the jobs that passed,
  with `cigen plan`. `cigen_gate` (`cigen_gate_<workflow>` with several workflows) stands for the skipped jobs as the
  one required check. A fork build records no pass. `cigen plan --job` takes `<name>:<id>` when the name a job runs as
  differs from its config id.
- On CircleCI, a job with `parallelism` skips too. Its recorder job, `cigen_record_<job>`, runs once every container
  has passed and saves the job's pass; `cigen_gate` doesn't check it, and a recorder that fails leaves no pass.
  `parallelism` must be a whole number: a parameter (`<< parameters.n >>`) or a quoted string is an error, since cigen
  needs the count to check every container.
- On CircleCI, each instance of a cigen `matrix:` job skips on its own: its hash step and the setup job's `cigen plan`
  both pass its entry (`--matrix`; `cigen plan --matrix <name>=<entry>`), so changing one entry's value or inputs reruns
  only that instance. Instances used to run on every commit.
- On CircleCI, a job that uses pipeline values (`<< pipeline.parameters.suite >>`) skips per value: its hash step, its
  recorder and the setup job pass each value it uses, and those of the jobs it needs, to `cigen hash --pipeline-value`,
  read from a heredoc the value can't end. A job using `pipeline.id` or `pipeline.number` always runs, and so does a job
  running an orb's command unless the orb is listed in `circleci: { orbs_without_pipeline_values: [...] }` and pinned to
  an exact version; a job that needs one of these always runs too. CircleCI's cache is shared by every branch, so anyone
  who can push can still write a pass that `main` will trust.
- On GitHub Actions, a job records its pass only under `push`, `pull_request`, `merge_group`, `workflow_dispatch` and
  `schedule`. Under any other trigger (`issue_comment`, `pull_request_target`, `workflow_run`) it may skip on a pass but
  never saves one. The skip cache is restored with `actions/cache/restore` and saved with `actions/cache/save`.
- `cigen generate` warns when a workflow on `pull_request_target`, `issue_comment`, `workflow_run` or another trigger
  that doesn't record checks out the pull request's code (an `actions/checkout` or `checkout:` `ref` naming its head or
  a `refs/pull/` ref) while any job keeps its passes in the GitHub Actions cache: that code runs in the default
  branch's cache scope and can save a pass `main` would skip on. An HTTP pass store refuses passes from those triggers.
- On GitHub Actions, each instance of a cigen `matrix:` job skips on its own: its hash step passes its entry, and the job
  is hashed as that instance runs it, so changing one entry reruns only that entry. A job that needs a matrix job hashes
  each of its instances, so it reruns when any one of them does. Instances used to run on every commit.
- A tracked symlink hashes by where it points and what it points at (a file's content, or the files under a
  directory), so changing its target reruns the job even when the target is outside the job's inputs. A link to a
  directory used to fail `cigen hash`, and a link that leaves the project or dangles now hashes instead of failing
  (#97).
- A git submodule under a job's input glob hashes by the commit it's pinned to, so pinning another commit reruns the
  job. It used to fail `cigen hash` with "Is a directory", checked out or not, and so did a link to a directory holding
  one. A glob that reaches inside a submodule (`vendor/lib/**/*.c`, `**/*.c`) now counts its pin too, and so does a
  link to a path inside one: before, the glob matched nothing there, and the link hashed the same whatever the pin
  when the submodule wasn't checked out, so the job skipped. A glob that can match anywhere (a leading `**`, or a bare
  name such as `README.md`) counts every submodule's pin, so a new pin reruns that job; anchor it with `/` to avoid
  that. The patterns cigen adds itself reach inside a submodule only by name (`node: { path: web }` with `web` a
  submodule counts its pin; `**/package.json` doesn't). A link chain into a submodule that isn't checked out, and a
  file a step names inside a submodule, count its pin too: before, both were dropped when it wasn't checked out. So
  does a local action that is a submodule (`uses: ./tools`), and a link that goes into a submodule and out again with
  `..` now hashes its target and the pin instead of hashing as dangling. Outside a git checkout, a project whose
  `.gitmodules` lists a submodule now fails to hash instead of hashing whatever is on disk there, and a module inside
  a submodule that isn't checked out says to check submodules out before the hash step.

### Install

- On GitHub, the steps that install cigen, record a job's pass and install Node under `act` run scripts from files
  `cigen generate` writes beside the workflows (`.github/cigen/install.sh`, `record.sh`, `act-node.sh`), instead of
  each step holding the whole script: a workflow with many jobs had passed GitHub's 512,000-byte limit on a workflow
  file, and GitHub didn't run it. Commit the files with the workflows (and the `.github/cigen/.gitattributes` beside
  them, which keeps their line endings LF). A job on Windows, or whose `checkout:` may not hold the files, keeps the
  scripts inline. The install step passes its version to `install.sh`, which fails when it installs another.
- `cigen generate` refuses a GitHub workflow over 512,000 bytes (`workflow_too_large`), which GitHub would never run, and warns
  (`workflow_size`) at 90% of that. The error points at the workflow's config (`.cigen/workflows/<name>`).
- Releases have Windows builds, `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc`, each a `.tar.gz` of `cigen.exe`
  and the two provider plugins (#45). `install.sh` installs them under Git Bash, MSYS2's 64-bit shells (`MSYS`,
  `UCRT64`, `CLANG64`, `CLANGARM64`) or Cygwin; `MINGW32` and `CLANG32` are refused. On Arm it reads the machine from
  `uname -s`, because Git Bash runs emulated as x64 there.

### Commands

- `cigen unclaimed` lists the files git tracks that no job's hash reads (declared or derived inputs), so a missing input
  shows before it causes a false skip. The config's files and the new top-level `unclaimed` globs (a README, docs, the
  generated CI config) are left out. It takes `--format json`, and `--check` exits 1 when any file is unclaimed, for CI.
  See [`cigen unclaimed`](https://cigen.dev/docs/cli/#cigen-unclaimed).
- `cigen modules list` lists the modules a job can name under `modules:`, with each one's summary, toolchain family,
  providers and parameters, and `cigen modules show <name>` shows one's parameters (default and meaning) and README.
  Both take `--format json`, for agents. See [`cigen modules`](https://cigen.dev/docs/cli/#cigen-modules).
- Every command run with `--format json` prints its errors as JSON on stdout (`{"errors": [...]}`), each with a stable
  `code` (`unknown_key`, `unknown_need`, `config_not_found`…), its file and key path, the message and the fix.
  `cigen generate` takes `--format json` too, and prints the files it wrote and its warnings, each with a code. Text
  output is unchanged. See [Errors as JSON](https://cigen.dev/docs/cli/#errors-as-json).
- `cigen check-toolchains <file> --hash <hash>` checks that the Rust toolchains a job installed are the manifests its hash covered,
  from the file `cigen hash --toolchains` writes; `cigen hash --rust-channels` (or `CIGEN_RUST_CHANNELS`) takes the
  manifests a planner resolved. See [`cigen check-toolchains`](https://cigen.dev/docs/cli/#cigen-check-toolchains).
- `cigen plan --github-decide` refuses a job named twice in `--hit`, `--hash` or `--always`, and a malformed `--needs`.
  `--needs` takes one edge each, so a job with several needs is named once for each of them.

### Config

- A `- modules:` step in a job's `steps:` puts its modules' steps there (`- modules: [ruby]`, or `- modules: all`), so a
  job can run a step of its own first, such as installing a native library before `bundle install`. Modules no marker
  names keep their place before the job's steps, and a job without one generates as before. `cigen validate` refuses a
  marker that names a module the job doesn't list, places one twice, or would run a module before one it needs
  (`module_placement`).
- A job whose `github:` block has `uses:` calls a reusable workflow: cigen generates only its `github:` keys and `needs`
  (no `runs-on`, checkout or steps, which GitHub refuses), and it always runs, also under the planner, since cigen
  doesn't hash the workflow it calls. So does every job that needs it, directly or through other jobs, and the
  planner's reason names the caller. Steps, inputs,
  `image` and the other keys only a job with steps can have, and `github:` keys GitHub doesn't allow on a calling job,
  are config errors (`reusable_caller`).
- A container job's `github: { container }` options (`options`, `env`, `ports`, `volumes`, `credentials`) are kept: they
  used to be dropped when the job's `image:` was a container image. A different `image` there is a config error. A job
  with a container `image:` and a `runs-on` of its own now runs in that image on that runner; the image used to be
  dropped.
- GitHub's step groups pass through: `parallel:`, `wait:`, `wait-all:`, `cancel:`, and `background: true` on a step.
  `parallel:` failed generation before. The steps of a `parallel:` group are written as top-level steps are, so cigen's
  `run: { name, command }` form works there. A job that runs a step in the background, or whose `background:` is an
  expression, waits for it before recording its pass.
- A cigen `matrix:` value that is a whole value where GitHub's workflow schema reads a boolean or a number (the job's
  `continue-on-error`, `timeout-minutes`, `strategy.fail-fast`, `strategy.max-parallel`,
  `concurrency.cancel-in-progress` and `environment.deployment`, and a step's `continue-on-error`, `timeout-minutes`,
  `background` and `wait-all`) keeps its YAML type: `continue-on-error: ${{ matrix.xfail }}` generates
  `continue-on-error: false`, where it used to generate `'false'`, which GitHub refuses as an invalid workflow file.
- The `services` module runs Postgres, Redis or MySQL beside the job as service containers, waits for each to accept
  connections, and sets the variables a job connects with (`PGHOST`, `REDIS_URL`, `DATABASE_URL` and the rest; MySQL
  gets `~/.my.cnf`). `database_url` names the variable the database URL goes in, or `false` for none (Rails' parallel
  tests give each worker its own database, which a `DATABASE_URL` would override). A version or image change reruns the
  job.
- A job's `services:` must name a service defined under the top-level `services`. `cigen validate` reports one that
  isn't, and says to use the `services` module when another job's module adds that name.
- `cigen validate` expands each job's modules for every provider, as `generate` does, so it reports what used to fail
  only at generation: a module that fails for one provider, two different services of one name, and a module listed
  before the one it needs.
- A cigen `matrix:` job's instances get their entry's values wherever the job says `${{ matrix.<key> }}` (steps,
  module parameters, `image`, `env` and the rest), so `rust: { toolchain: '${{ matrix.rust }}' }` installs each entry's
  toolchain. A module checks each value as it checks a literal one. A job can't have both a cigen `matrix:` and a
  GitHub `strategy`.
- Inside an expression, `matrix.<key>` becomes the instance's value as a literal: in `${{ }}`, and in an `if:`
  without it (`if: matrix.target != ''`), which GitHub reads as an expression (#106). A command whose steps read the
  matrix gets each instance's values too; one that declares parameters and reads the matrix is an error (#105). Matrix
  values may be booleans and integers, kept as such in expressions (`!matrix.experimental`); a number with a fraction
  (`3.10` reads as 3.1), a plain value YAML reads as something else (`0x10`, `+5`, `True`, `~`), or a value with
  `${{` is an error, naming its line. In a condition (a step's `if:`, or `github: { if: }`), a `${{ matrix.<key> }}`
  with other text around it is an error; another key named `if`, such as an action's input, is text. A bare `if:` may
  name `needs.setup-matrix` or `inputs.run-matrix`.
  Any other read (`toJSON(matrix)`, `matrix['os']`) is an error, so no `matrix.` reference reaches a generated job.
- A job's or step's `env` values may be numbers or booleans (`RUST_BACKTRACE: 1`, passed on as `'1'`). A list, a
  mapping or an empty value is an error that names the key (#48).
- The `kache` module caches Rust compiles with [kache](https://github.com/kunobi-ninja/kache), at a pinned release:
  the store is in the Actions cache on GitHub and in CircleCI's cache, one per job, saved only on `save_branch` (on
  GitHub, only under a trigger that runs its own ref's code). The CircleCI download is checked against pinned
  checksums. A setup that fails compiles without kache, and a change to the version or a `.kache.toml` reruns the job.
- The `ruby` module installs Ruby (`ruby/setup-ruby` on GitHub, the job's `cimg/ruby` image on CircleCI, whose tag must
  be an exact version), runs a frozen `bundle install` and caches the gems, keyed by the Ruby that runs, the OS release,
  the Bundler groups and the lockfile. `without`, `with` and `only` set `BUNDLE_WITHOUT`, `BUNDLE_WITH` and
  `BUNDLE_ONLY`, and the key also names those the job sets in its own `env:` and Bundler's local config, so gems installed for one set of groups
  never restore into another. Gems are saved on GitHub only under a trigger that runs its own ref's code, and on
  CircleCI each branch saves under its own name, so `save_branch` never restores another branch's gems. `.ruby-version`,
  `.tool-versions`, `Gemfile`, the lockfile, `.bundle/config` and the gemspecs (path gems' too) are inputs. A nightly
  Ruby (`head`) or `system` is refused, since it changes under one name.

### CircleCI

- A job's `circleci:` block reaches the generated job (`working_directory`, `shell`, `machine` and the rest), its
  `environment` merges with `env:`, and `context` and `serial-group` go on the workflow entry. 0.2.0 kept only
  `resource_class` and `parallelism`. Keys that clash with what cigen writes are errors with the fix.
- A job with no `image` runs in `cimg/base` at a tag each release pins, where 0.2.0 wrote `ubuntu-latest`, a GitHub
  runner label, as its Docker image.
- The setup job passes pipeline parameters on to the continued pipeline unchanged. It used to build their JSON by
  putting each value in quotes, so a string holding a `"` or a newline stopped the pipeline from continuing, and a
  backslash could arrive changed (`a\tb` as a tab). It now writes the JSON with `jq`.
- The shallow checkout (`checkout: { shallow: true }`) fails when it can't check out the pipeline's commit, where it
  used to check out the branch's tip, which can be a newer commit. A tag pipeline fails when the tag has moved since,
  and a pull request from a fork fetches `refs/pull/<number>/head`.

## 0.2.0

cigen was rebuilt from 0.1.0 as a CI compiler whose job is skipping work that already passed. The config format changed,
so a 0.1.0 config needs editing: `cigen validate` lists everything to change.
[STATUS.md](https://github.com/DocSpring/cigen/blob/main/internal_docs/STATUS.md) lists what works and what doesn't yet.

### Upgrading

- Input globs now match with gitignore's rules, and job hashes cover more than before (below), so most job hashes change
  once. Every job with `inputs` runs on its first push after upgrading, and skips again from then on.
- A job that needs a job with `modules` gets a new hash once, so it also runs once.

### Known limits

- A skipped job still starts a runner: it checks out, installs cigen and hashes before it skips. A planner job that
  decides before any job starts is planned.
- CircleCI jobs don't skip yet.
- Passes live in the GitHub Actions cache, so they're scoped by branch and evicted after 7 days unused.

### Commands

- `cigen validate` checks a config without generating anything and lists every problem, each with its file, key path
  and what to change. `--format json` prints them as data.
- `cigen explain <job>` shows what a job's hash covers: each input and the files it matched, what cigen adds on its own
  and why, the hashes of the jobs it needs, and the hash itself, which is what `cigen hash --job` prints.
- `cigen expand` prints the whole config, from either layout, as one `cigen.yml`.
- `cigen replay` estimates how many job runs cigen would have skipped over a project's git history, with no CI. It walks
  first-parent commits (`--last 100`, or a range such as `v1.2.0..main`), checks each out in a temporary worktree, and
  hashes every job as `cigen hash --job` does in CI. `--config` replays a config written for a project whose history
  has none, and `--format json` prints the result as data. It's an estimate from a model, and the
  [docs](https://cigen.dev/docs/replay/) say what the model assumes.
- `cigen plan` is the two halves of a CircleCI setup job that skips jobs which already passed: it writes each job's
  hash, then the config to continue the pipeline with, without the jobs that passed. The CircleCI provider doesn't
  generate a setup job that calls it yet, so CircleCI jobs don't skip in this release.

### Config

- One schema in two layouts. `cigen.yml` holds the whole config. `.cigen/` is the same document split into files:
  `config.yml`, `commands/<name>.yml`, `workflows/<name>.yml` and `workflows/<name>/jobs/<job>.yml`. Both load to the
  same config and hash the same. Having both layouts, or a key defined in two files, is an error.
- Strict keys: an unknown key is an error that names its file and key path and says what to write instead. Every
  unknown key is reported in one run, not one per fix.
- Renamed: `requires` is now `needs`, `source_files` is now `inputs`, `source_file_groups` is now `input_groups`, and
  `provider: github-actions` is now `provider: github`. Input groups can include other groups (`@group`).
- Keys only one provider understands go in a `github:` or `circleci:` block, at the top level, in a workflow or in a
  job. cigen passes them through untouched. GitHub's `on:`, `permissions` and `concurrency` live in the workflow's
  `github:` block.
- Keys for features that were never built are now errors: `skip_if`, `trigger`, `runner`, `docker_build` and others.
- JSON schemas for editors in `schemas/v1/`, generated from the types the loader uses.
- Steps keep every key they're given (`name`, `if`, `id`, `shell` and the rest), and those keys are hashed. 0.1.0
  dropped the keys it didn't model.
- Modules: a job's `modules:` list adds steps and inputs from a registered module. A mistake in one (an unknown module or
  parameter, or a module's own complaint, such as no `Cargo.toml` at its `path`) is a config error that `cigen validate`
  reports with the rest. There are three modules:
  - `rust` installs the toolchain, caches cargo's downloads and `target/`, and makes the Cargo files and toolchain pins
    inputs. With `path:`, those include the workspace's `Cargo.toml`, `Cargo.lock`, toolchain pins and
    `.cargo/config.toml` in every folder above `path`, since cargo reads them too.
  - `node` installs Node at the version the project pins (`.nvmrc`, `.node-version`, `engines.node`, or `version:`),
    sets up npm, pnpm or Yarn from `packageManager` or the lockfile, runs a frozen install, caches the downloads by
    lockfile, and makes the package files inputs, including the paths every `.yarnrc.yml` under `path` names.
  - `playwright` (GitHub Actions only, listed after `node`) installs the browsers for the installed Playwright version,
    with a cache. On Linux it installs their system packages from a `.deb` cache that only `save_branch` (`main`)
    saves.
- With `stage_prefix` on, a job needs the instances of a job in its own stage when there are any, and every instance in
  the other stages otherwise.
- Matrix job names are valid on both GitHub and CircleCI: other characters become `_` (`1.90` gives `test-1_90`), and
  two names that come out the same are an error.

### GitHub Actions

- A step that names a command is replaced by the command's steps, with `<< parameters.x >>` filled in. A missing or
  undeclared parameter is an error.
- A job's `services` become service containers, from the top-level `services` definitions.
- The top-level `github:` block is merged into every workflow, and a key the workflow's own `github:` block sets wins.
- A step the provider can't render is an error naming the job and step, where 0.1.0 silently dropped it.
- Jobs that skip install the cigen release that generated the workflow, checked against its `.sha256`, or take cigen
  from a job that builds it (`cigen_install: { job: <id> }`). `CIGEN_RELEASE_URL` on the runner points the download at
  a mirror.
- Hash steps and the generated header name the config the workflow came from (`cigen.yml` or `.cigen`).
- A job in a subdirectory (`jobs/build/test.yml`) is hashed by its config id, `build/test`, where its hash step used to
  fail; `cigen_install` takes the config id too.
- The default `on:` includes `merge_group`, so a merge queue's required checks report. Under a queue, a job the pull
  request changed runs three times today: on the pull request, in the queue and on `main`.

### CircleCI

- Strings that CircleCI's YAML 1.1 would read as something else (`yes`, `no`, `1_000`, `1:20`) are quoted in the
  generated config, so they stay strings.
- A literal `<<` in a generated CircleCI string (a shell heredoc such as `cat <<EOF`) that isn't a `<< pipeline.* >>`,
  `<< parameters.* >>` or `<< matrix.* >>` tag is an error naming the job and step, with the fix `\<<`, before
  CircleCI fails the pipeline with "Unclosed '<<' tag".

### Skipping

- A job's hash covers more than its declared `inputs`: the commands it uses, the services it names, the top-level
  provider blocks, every project file its steps name (scripts, local actions), and the root toolchain pins, lockfiles
  and `package.json` `packageManager`.
- A job's hash covers the hashes of the jobs it `needs`, transitively, since a job usually uses what the jobs before it
  made.
- Every `package.json` is an input, since `npm run` runs the scripts in it.
- Each entry of a GitHub `strategy` matrix has its own hash and skip key, so one entry passing no longer skips the
  others.
- Input globs match with gitignore's rules: a glob with no `/` matches at any depth, so `**/*.md` and `*.md` include the
  root's files, and a glob naming a directory matches everything under it.
- The GitHub Actions skip-cache key was a constant string, so a job could skip after its inputs changed. It's now the
  job's hash, and end-to-end tests run the generated workflows in a GitHub Actions simulator to check that changed
  inputs run and unchanged ones skip.
- Generated output is deterministic.

### Install

- Release archives for Linux (static musl builds, x86_64 and arm64) and macOS (x86_64 and arm64). Each holds `cigen`
  and its provider plugins, with a `.sha256` beside it.
- `install.sh` installs the latest release or a given version, after checking the archive's SHA-256:
  `curl -fsSL https://cigen.dev/install.sh | sh`.
- The `docspringcom/cigen` Docker image has cigen and both providers, tagged with the version and `latest`.
- cigen finds its provider plugins in `CIGEN_PLUGIN_DIR` when that's set, otherwise beside its own executable. It no
  longer falls back to a path from the machine that compiled it.

### Docs

- The site and docs moved to [cigen.dev](https://cigen.dev). Every page is also served as Markdown (add `.md` to its
  address), with `/llms-full.txt` holding them all, for agents.
- cigen.dev has pages [comparing](https://cigen.dev/compare/) cigen with paths filters, Nx, Turborepo, Bazel and other
  tools, and a [blog](https://cigen.dev/blog/).

## 0.1.0

The first release (September 2025).
