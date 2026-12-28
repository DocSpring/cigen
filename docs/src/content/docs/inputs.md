---
title: Inputs
description: What a job's hash covers. Declared inputs, input groups, and the inputs cigen derives for itself.
---

A job's `inputs` say what its result depends on. When nothing in a job's hash has changed since it last passed, the job
skips. A job without `inputs` always runs.

## `inputs`

A glob, or a list of globs, `@group` references and [command inputs](#command-inputs):

```yaml
# cigen.yml
provider: github

input_groups:
  rust: ['src/**/*.rs', 'Cargo.toml', 'Cargo.lock']
  rust_tests: ['@rust', 'tests/**']

workflows:
  ci:
    jobs:
      test:
        image: rust:latest
        inputs: ['@rust_tests', 'fixtures/**/*.json']
        steps:
          - run: cargo test
```

Globs are relative to the project root, the directory that holds `cigen.yml` or `.cigen/`. In a git repository they
match the files git tracks (`git ls-files`), so build output and untracked files never change a hash. Outside one, the
same rules apply to the files on disk. A checkout owned by another user, as in a container job, works too. If git fails
for any other reason, `cigen hash` stops with git's message rather than guess at the files.

Files cigen finds by itself, such as a module's lockfile and version files or a script a step
names, are read as CI's checkout would have them. A file git ignores never counts, so a local `Cargo.lock`, a
`.node-version` only you have, or build output changes neither what a module picks nor the hash. A tracked file counts
with its content from disk. An untracked file git doesn't ignore counts as the disk has it, since it's about to be
committed; before a project's first commit, that's every file it doesn't ignore. The [planner](/docs/skipping/) hashes on its own runner, so it
leaves out a job whose hash reads an untracked file, and the job hashes the file on its own runner. Your repository decides, never a
nested one inside it that it doesn't track as a submodule. A tracked file a sparse checkout left off the disk is read
from git as the commit has it, and a link among them is followed. In a partial clone (`--filter=blob:none`) cigen
fetches a blob the clone lacks from its promisor remote, first with the credentials git already has: `actions/checkout`
leaves its token in `.git/config` unless you set `persist-credentials: false`. If you do, set `CIGEN_CHECKOUT_TOKEN` to
a token that can read the repository. cigen sends it only to an `https://` remote, as an HTTP header scoped to that
remote's URL with redirects off, through the environment of that one `git fetch`, and never writes it to
`.git/config`. A file git can't give (a blob the fetch couldn't get, a link loop) makes the hash a value used once, so
the job runs. So does a job with a local action outside the sparse set whose steps use `$GITHUB_ACTION_PATH`: cigen
can't hash it there. A link the sparse checkout left out is read from git: its text, where it
leads and what it reaches hash as in a full checkout. Outside a git repository the disk answers.

In a git repository each file is hashed the way git stores it: by its git object ID (the blob
`git add` would store), its mode, and what decides the bytes a checkout writes for it. Those are its `text`, `eol`,
`filter`, `working-tree-encoding`, `ident` and legacy `crlf` attributes, a filter's own config, and `core.autocrlf`
and `core.eol`.
So making a file executable reruns the job, and so does a `.gitattributes` line-ending rule or a change to a clean
filter's config (Git LFS's, say), though the stored blob stays the same. On GitHub Actions, once the
[checkout check](/docs/skipping/) has passed, cigen reads the IDs from git's index without opening the files. Anywhere
else (your machine, CircleCI) it runs `git hash-object` on the files on disk, so an edit you haven't staged counts, and
a clean checkout hashes as CI does. CI reads the attributes from the index too, so an untracked `.gitattributes`
changes only the hash on your machine. A filter counts by its config and by the files in your repository its
commands run. When a smudge command runs `sh tools/smudge.sh`, that script is hashed, and so is
every tracked file it names in turn. cigen reads those commands and scripts only when each line is plain words: an expansion, a quote, an operator, a `cd`, `env`, an assignment before a command, or an option that names a path or another directory (`--config=tools/c.yml`, `-C dir`) makes the hash a value used once, and so
does a path that git doesn't track. Git LFS's `lfs.fetchinclude`, `lfs.fetchexclude` and `.lfsconfig` count too. A tracked file a sparse checkout
left off the disk hashes by the index's ID. When the sparse checkout also left out a `.gitattributes`, an untracked
`.gitattributes` on disk makes the hash a value used once, so the job runs: commit it or remove it. Outside
a git repository, files hash by their bytes.

A symlink counts as a file, as in git, and the hash covers both where it points and what it points at: re-pointing it,
changing the file it points at, or adding a file under a directory it points at reruns the job, even when the target is
outside the job's inputs, and outside the project when the project is a directory inside a larger repository. A link
that leaves the repository, or points at nothing, counts by where it points. A link to a file git doesn't track (an
ignored file, say) reads it from disk, which errs towards rerunning; a link to a directory counts the files git tracks
under it. A glob also matches through a link to a directory, as a shell would:
`linkdir/**` matches every file behind `linkdir`, `linkdir/*.yml` the YAML files directly in it, and `**/*.md` the
Markdown files behind any link. Each link a glob matches a file through counts by where it points as well, so adding a
link, or pointing one elsewhere, reruns the job even when the glob already matched those files by their own paths. A
link out of the repository counts by where it points when the glob starts with its name (`ext/**`), since cigen can't
see behind it. A glob matches round a loop of links, up to 16 links deep (`d/self/self/*.yml`, with `d/self -> .`),
and the links in the loop don't count. An exclude matches each file by its own path only, not through a link. A link to
a submodule counts by the submodule's pin.

A git submodule under an input glob counts by the commit it's pinned to, as git tracks it: pinning another commit reruns
the job, and nothing inside the submodule counts, so editing its files without committing a new pin doesn't. It hashes
the same whether the submodule is checked out, left empty, or gone. A glob that reaches inside a submodule
(`vendor/lib/**/*.c`, `vendor/lib/src/a.c`, `**/*.c`) counts the submodule's pin in the same way, since git lists
nothing inside it. So does a link to a directory that holds one, or to a path inside one. `.gitmodules` counts when it's
an input, and in every job whose checkout brings in submodules. A link whose path goes into a submodule and out again
(`e2e/assets/src/../../t.ts`) counts the file it ends at and the submodule's pin. `cigen explain` lists each submodule
an input counts as `submodule <path> at <pin>`. A job whose checkout sets `submodules`, or that runs `git submodule`
(in its own steps or in a local action's), counts every submodule's pin and `.gitmodules`, inputs or not ([skipping](/docs/skipping/#checkout-options)).

A step that runs `git submodule update --remote` makes the job always run, even with
`strict_inputs: false`, whatever git options come before `submodule`: it moves each submodule to its branch's newest
commit, which no pin in the commit holds. So does a `git submodule foreach` whose command can move a submodule
(`git submodule foreach git pull`, `git submodule foreach git checkout main`). With `strict_inputs: false`, only a git
subcommand known to leave the pin is set aside there, such as `git clean`, `git lfs pull`, `git reset --hard` or
`git reflog expire`. With strict inputs, every `foreach` is refused, since it runs a command.

The pin is read from git, so outside a git checkout (a tree copied without `.git`) a project whose `.gitmodules` lists
a submodule can't be hashed: every `cigen hash` there fails, saying so, rather than hashing whatever is on disk. Without
`.gitmodules`, hashing outside git works as usual.

A glob that can match anywhere (a leading `**`, or a name with no `/`, such as `README.md`, which cigen reads as
`**/README.md`) also counts every submodule's pin, since a file it matches could be inside any of them: a new pin in any
submodule reruns the job. Anchor it with `/` (`/README.md`) to avoid that. The patterns cigen adds itself count a
submodule differently ([derived inputs](#derived-inputs)).

The rules are gitignore's, which err towards matching more files: a glob that matches too little would skip a job whose
inputs changed.

| Glob           | Matches                                                                                                   |
| -------------- | --------------------------------------------------------------------------------------------------------- |
| `*.md`         | Markdown files everywhere: a glob with no `/` matches at any depth, like `**/*.md`.                       |
| `/*.md`        | Markdown files at the root only: a leading `/` (or `./`) anchors a glob to the root.                      |
| `docs/*.md`    | Markdown files directly in `docs/`: a glob with a `/` starts at the root, and `*` stays in one directory. |
| `docs/**/*.md` | Markdown files in `docs/` and every directory under it: `**/` is zero or more directories.                |
| `docs/**`      | Every file under `docs/`.                                                                                 |
| `/docs`        | Every file under `docs/`: a glob that matches a directory matches every file under it.                    |
| `docs`         | Every file under each directory named `docs`, at the root or deeper (`site/docs/`).                       |
| `src/{a,b}/**` | Every file under `src/a/` and under `src/b/`: a brace group stands for each of its alternatives.          |

A file name with no `/` matches that name in every directory: `Cargo.lock` includes `tools/Cargo.lock`. Write
`/Cargo.lock` for the root one only.

Separate directories with `/`, on Windows too. In a glob `\` escapes the next character (`docs/\[x\].md` is the file
`docs/[x].md`), so `docs\guide` would match nothing and the job would skip whatever changed there. cigen refuses a `\`
that doesn't escape a glob character, a `\\`, and any glob with a `\` that matches no files, and suggests the `/`
spelling.

A brace group (`{a,b}`) stands for each of its comma-separated alternatives, in includes, excludes, input groups and
`repo.glob` alike, and one alternative may be empty (`{,.}env` is `env` and `.env`). One glob may stand for at most
1024 patterns. A group inside another, or a brace without its pair, is an error. Write `\{` or `\}` for a brace in a
file name: a pattern that matches nothing through its braces, but names a file with them in its name, is an error that
says so. A matrix value (`${{ matrix.os }}`) isn't a group. Brace expansion is new: in 0.4.0
and earlier, a glob with braces matched nothing, so a job whose inputs used one skipped when those files changed
(#687).

A glob that starts with `!` is an error. In gitignore it would exclude files, but in a list of inputs it would be a glob
of its own that matches nothing. Use an [exclude](#excludes) instead. A `!` later in a glob is an ordinary character
(`docs/!notes.md`), `[!x]` is a negated character class, and `/!notes.md` names a root file whose name starts with `!`.

### Inputs that match nothing

A misspelled input leaves the file the job reads out of its hash, so the job skips when only that file changes.
`cigen validate` warns about an include that matches no file git tracks, code
`input_matches_nothing`: a path, naming a tracked file of the same name when there is one (`/lit-localize.json` when git
has `web/lit-localize.json`), and a glob only when its fixed folder doesn't exist (`web/src/locales/**` with no
`web/src/locales/`). A file git doesn't track yet but doesn't ignore is about to be added, so it isn't warned about. An
ignored file, a stale local copy or build output, doesn't count: CI's checkout never has it.
`cigen validate --strict` fails on any warning but a [step set aside](#strict_inputs), for CI.

A glob whose folder exists but that matches no file git tracks, such as `**/*.snap` before the first snapshot, may be
meant for files added later. It gets a note instead, code `input_glob_matches_nothing`, which
`cigen validate` lists and `cigen generate` prints. It names the job and the input, and asks you to check the path and
any symbolic link on the way if the glob should match. `--strict` doesn't fail on it, and a glob that matches files git
doesn't track yet but doesn't ignore gets none.

## Excludes

**An exclude is your promise that the job doesn't read those files at run time.** cigen keeps only what it can see the
job read: files its steps name, what its modules add, lockfiles and toolchain pins. Everything else an exclude covers
leaves the hash, and a change there skips the job.

Write `inputs` (or an input group) as a mapping of `include` and `exclude`:

```yaml
# cigen.yml
provider: github
input_groups:
  # The core: everything but the plugins, themes and docs.
  core: { include: ['**'], exclude: ['plugins/**', 'themes/**', 'docs/**'] }
workflows:
  ci:
    jobs:
      core-tests:
        inputs: ['@core']
        steps:
          - run: make test
      chat-plugin:
        inputs: { include: ['@core', 'plugins/chat/**'], exclude: ['**/*.md'] }
        steps:
          - run: make test-chat
```

A list's files are its includes' files minus its excludes' files. Excluding everything except a few paths (`**` less
`plugins/**`) is safer than listing what's left: a new top-level directory is an input as soon as it exists, where a
written-out list would miss it until someone adds it.

- **Anchor your excludes.** An exclude follows the same glob rules as an include (the table above), so one with no `/`,
  or only a trailing one, matches at any depth: `exclude: ['docs']` and `exclude: ['docs/']` also drop
  `src/app/docs/helper.rb`, and a change there skips the job. Unlike gitignore, `docs/` also drops a plain file named
  `docs` (`src/docs`). For an include, matching more is the safe side; for an exclude it's the risky one. Write `/docs`
  or `docs/**` for the root's `docs/` only, and keep a bare name (`*.md`, `.DS_Store`) for files you mean to drop
  everywhere.
- **No order.** An exclude never re-includes, and the order of the globs means nothing.
- **Scope.** An exclude applies to everything in the list it's written in. A group's exclude removes files only from
  that group's includes, so `['@core', 'plugins/chat/**']` keeps `plugins/chat/`. A job's exclude removes files from
  everything the job declares, its groups included.
- **Derived inputs stay.** An exclude never removes a file a step names, a file a module adds, a lockfile or a
  toolchain pin. `cigen explain` marks such a file "inside an exclude, kept".
- **Submodules.** An exclude drops a submodule's pin only when it covers the submodule's path (`vendor/lib` or
  `vendor/**`), never by reaching inside it.
- **Hashes.** `inputs: [a]` and `inputs: { include: [a] }` hash alike, so moving to the mapping reruns nothing. Adding,
  removing or editing an exclude reruns the job once.
- **Errors.** An empty `include`, an empty `exclude`, an exclude that's also an include, a `@group` or a leading `!` in
  `exclude`, an `include` or `exclude` written as one string rather than a list, and any other key in the mapping. Each
  error names the key and where it is (`workflows.ci.jobs.check.inputs`, `input_groups.core`).
- **Warnings** (`cigen validate` and `cigen generate`): an exclude that removes nothing (a typo or a stale path),
  one that matches files only ignoring case (globs are case-sensitive, so it removes nothing), excludes that remove
  every file an input matches, and an exclude that covers a file the job derives.

`cigen explain` shows each include's file count after its excludes, then each exclude, where it was written and how many
of the include's files it covers (a file two excludes cover counts under both). The JSON gives every pattern an
`excluded` list of `{pattern, from, files}`. `cigen unclaimed` reports a file every job excludes.

## `input_groups`

Named lists of globs at the top level. A job refers to one as `@name`. A group can include other groups. A reference to
a group that doesn't exist is an error, and so is a cycle:

```yaml
# cigen.yml
# error: Input groups reference each other in a cycle
provider: github

input_groups:
  app: ['src/**', '@shared']
  shared: ['lib/**', '@app']

workflows:
  ci:
    jobs:
      test:
        inputs: '@app'
        steps:
          - run: make test
```

## Command inputs

Some things a job depends on move without a commit: today's date for a nightly image rebuild, the latest release of a
tool the job downloads. A command input puts what a command prints into the job's hash, so a new value reruns the job.
Write it as a mapping in `inputs` or in an input group, beside the globs:

```yaml
# cigen.yml
provider: github

input_groups:
  daily:
    - command: date -u +%F
      name: SECURITY_UPDATES_DATE

workflows:
  ci:
    jobs:
      image:
        inputs: ['Dockerfile', '@daily']
        steps:
          - run: docker build --build-arg "UPDATES=$SECURITY_UPDATES_DATE" .
      cli:
        inputs:
          - src/**
          - command: gh release view --repo cli/cli --json tagName --jq .tagName
            name: CLI_VERSION
            timeout: 10
        env:
          GH_TOKEN: ${{ github.token }}
        steps:
          # The script reads $CLI_VERSION itself.
          - run: ./scripts/check-cli.sh
```

- `command` runs as `bash --noprofile --norc -eo pipefail -c '<command>'`, from the project root, with stdin closed.
  Its stderr goes to the step's log. The hash covers the command's text and the SHA-256 of its stdout exactly as
  printed: nothing is trimmed, so a trailing newline counts.
- `name` (optional) gives the job's steps the hashed output as that environment variable, so the build uses the value
  its hash covers rather than running the command again (a `date` that crosses midnight between the two would otherwise
  build one day under the other's hash). The variable holds the output less one trailing newline: `date -u +%F` gives
  `2026-12-09`. The hash covers every byte. It's set by the job's hash step, so a job that never skips (no skip flow)
  doesn't get it, and an output an environment variable can't hold (not UTF-8, or a NUL byte) counts as a failure. A
  named output may be at most 64 KiB, since it travels to the job through the plan's job outputs, which GitHub caps
  (1 MB each, and in total per job); an unnamed one hands on only its digest, so it may print up to 1 MiB.
- A step that starts or pulls an image by the variable (`docker run "example/ci:base-${BASE_TAG}"`) has that image
  looked up as the command's output fills it in. See
  [moving image tags](/docs/skipping/#moving-image-tags).
- `timeout` is whole seconds from 1 to 60 (default 5). When it runs out, the command's process group is killed (a child
  that left the group, with `setsid`, survives). The same command with two timeouts is two inputs: each runs on its own,
  so one that times out doesn't change the other.
- `reads` is optional. It lists, as globs, the project files the command reads:
  `reads: [docker/base/**, versions/**]`. They count as the job's own file inputs, so a change to them reruns the job
  whatever the command prints. Under a [sparse planner checkout](/docs/skipping/#the-planners-runner)
  (`planner: { checkout: sparse }`) every command input needs it: the plan runs the command in a checkout that holds
  only the config, the root's files and the folders these globs start with (plus the folder of each script path the
  command names, such as `scripts/` for `sh scripts/tag.sh`). A file the command read outside them would be missing,
  and the command would print a value that's wrong but the same from commit to commit, so a change to that file would
  skip the job. A `reads` glob must start with its folder (`config/**/*.yml`, not `**/*.yml`) for the sparse checkout
  to hold it. Commands that read only git's index (`git ls-files -s`) need no files checked out.
- Editing the command, its `name`, its `timeout` or its `reads` reruns the jobs that list it. Only those jobs: a command input
  changes no other job's hash, except through `needs`, like any input.
- **A command that fails makes the job run, never skip.** A non-zero exit, no output at all, a timeout, more than 1 MiB
  of output (64 KiB with `name:`), or a command that can't start gives the input a value no other run has, with a
  warning naming the command and what went wrong. The job runs, and the pass it records is under that one-off hash,
  which nothing matches. Its variable is then empty, and the job's own steps work out the value as they would without
  cigen.
- Where it runs and what it costs: see [command inputs](/docs/skipping/#command-inputs) on the skipping page.
- `cigen explain` lists each command under the inputs it hashed, with its exit status, its output's SHA-256 and length,
  and how long it took. Neither it nor the plan's step summary prints the output, which may hold something an API
  returned. `cigen explain` and `cigen hash` run the command on your machine, network calls included, so they agree
  with CI on the same day.
- **A named output isn't secret.** It's handed to the job as text, so it shows wherever CI shows a job's environment:
  in the log's environment header of the hash step (the plan's `command_outputs_<job>` output) and of every step after
  it, in `$GITHUB_ENV` or `$BASH_ENV`, and in the job's `environment` in CircleCI's continuation config. Don't name a
  command that prints a token. An unnamed output leaves the plan only as its SHA-256 and length; the command's stderr
  goes to the log either way.

**Errors** (each names the job or the group): an empty `command`; `${{ … }}` or a CircleCI `<< pipeline.* >>` or
`<< parameters.* >>` value in it (cigen runs the text itself, so the provider never fills them in: read the value from
an environment variable instead); a `timeout` outside 1 to 60; a `name` that isn't an environment variable's name or
starts with `CIGEN_`, `GITHUB_` or `RUNNER_`, or is `NODE_OPTIONS` or `CI` (GitHub's runner won't set those through
`$GITHUB_ENV`); a `name` that changes which programs or scripts later steps run (`PATH`, `CDPATH`, `BASH_ENV`, `ENV`,
`LD_PRELOAD`, `PYTHONPATH`, `NODE_PATH`, `GIT_EXEC_PATH`, `CC`, `RUSTC_WRAPPER`, `RUSTFLAGS` and the others a step
may not set to a value cigen can't read), since the output could name a project file the job doesn't hash; a `name` on a job that always runs (no skip flow, so no hash step to set it); two command inputs of one
job with the same `name`, or a `name` the job's own `env:` sets; a `reads` entry that isn't a glob of project files
(starting with `/`, `!` or `@`, or holding `..`); under a sparse planner checkout, a command input without `reads`, or a
`reads` glob that starts with a glob; any other key; and a command input on a job that runs on Windows, which
`cigen validate` names:

```yaml
# cigen.yml
# error: job `release` runs on Windows (GitHub Actions) and has a command input
provider: github
workflows:
  ci:
    jobs:
      release:
        image: windows-latest
        inputs: ['src/**', { command: date -u +%F }]
        steps:
          - run: make release
```

## Derived inputs

A job's result depends on more than the files it lists, and a missed input is the worst bug a skipping system can have:
the job skips when it should have failed. So `cigen hash` adds the inputs it can find for itself. Each rule errs towards
including too much, because an extra input costs a rerun, while a missing one hides a failure.

On top of the job's `inputs`, a job's hash covers:

- **cigen's version**, the job's id and workflow, the **job's own definition**, and its **workflow's settings**.
  Changing a step reruns the job.
- **The jobs it `needs`**, each by its whole hash, and so the jobs those need too. A job usually uses what the jobs
  before it made, so a change that reruns `build` also reruns the `test` that needs it. A job it doesn't need isn't in
  its hash.
- **Commands** the job uses, and the commands those use.
- **Services** the job names.
- **Top-level provider blocks** (`github:`, `circleci:`), which shape every generated job.
- **Files its steps name.** Any word in a step that is a path to a project file: `sh scripts/check.sh`,
  `require('./.github/wait-for-checks.js')`, a file in an action's `with:`. A word is looked up from the project root
  and from each directory the step may start in (from 0.3.0), where 0.2.2 and earlier look only from the project root.
  Those directories are its `working-directory` (a CircleCI run step's `working_directory`), GitHub's
  `defaults.run.working-directory` (the job's, the workflow's or the top-level `github:` block's), and any directory a
  `cd` or `pushd` in the step moves to, so `cd tools && sh check.sh` names `tools/check.sh`. cigen follows the script as
  the shell runs it: each `cd` from wherever earlier ones went (`cd tools && cd sub` reaches `tools/sub`), including
  directories the script creates (`mkdir -p build && cd build && sh ../configure`), with quotes read as the shell reads
  them (`cd "a b"` is one directory). A command after `&&` or `||` runs only where the one before succeeded or failed,
  each branch of an `if` starts where its condition went, and a `cd` that may not run leaves the script in either place
  (`test -d app && cd app; sh x.sh` looks for `x.sh` in `app` and at the top). A failing command stops the script under
  errexit (GitHub's default `bash -e` and `sh -e`, CircleCI's `bash -eo pipefail`), and not without it
  (`shell: bash {0}`, `set +e`, PowerShell, cmd). A subshell, `popd` and `cd -` put the script back where it was. Under
  PowerShell or cmd (a step's `shell`, `defaults.run.shell`, or a Windows runner), a backslash separates paths
  (`cd tools\sub`). The workspace is the project root however it's written: GitHub's `${{ github.workspace }}` or
  `$GITHUB_WORKSPACE` (quoted or not), or the CircleCI job's `working_directory` (`~/project` by default) as `~/`,
  `$HOME/` or `/home/circleci/`. A path inside a submodule (`sh tools/check.sh`, with `tools` a submodule) counts the
  submodule's pin, whether it's checked out or not, and so does a local action that is a submodule (`uses: ./tools`) or
  sits inside one.
- **Folders a step gives a script**. A project script the step runs may read or run any file in
  a folder it's given (`tools/check.sh tools`, `sh tools/check.sh tools`), so every tracked file in that folder is an
  input: adding `tools/x.sh` reruns the job. An option's value counts too (`--dir tools`, `--dir=tools`), and the
  project root (`.`, `./`, `"$GITHUB_WORKSPACE"`) makes every file an input. Only a plain word given to a project file
  the step runs counts, either as the program or as the script a shell or interpreter runs. A folder by a variable
  cigen can't see is refused, or set aside under `strict_inputs: false`. A folder given to `ls` or `echo` doesn't. `cigen explain`
  lists it as `tools/** (a folder a step gives a script: …)`.
- **Docker builds.** A build reads every file in its context and its Dockerfile, so both are in
  the hash. cigen reads `docker build`, `docker buildx build`, `docker image build` and `docker builder build` (or
  `podman`) wherever `docker` stands in a script's command (`sudo docker build`, `timeout 600 docker build`), and the
  `docker/build-push-action` action. GitHub reads an action's owner, repository and inputs in any case, and so does
  cigen: `Docker/Build-Push-Action` with `Build-Contexts:` is read too. A script's context and
  `-f` file are looked up from each directory the step may be in, as other paths are, the step's start included: `cd img && docker build .` hashes the whole project, while
  `docker build img` hashes only `img`. The action's are looked up from
  the workspace: no `context` (the commit's tree) or `.` is the whole project, and `{{defaultContext}}:img` is `img`.
  A build's `.dockerignore` narrows its context, so a file it leaves out doesn't rerun the job. BuildKit reads the
  Dockerfile's own ignore file (`docker/App.Dockerfile.dockerignore` beside `docker/App.Dockerfile`), else the
  context's. The legacy builder reads only the context's. cigen counts a build as BuildKit when it's
  `docker buildx build` or `docker/build-push-action`, or when `DOCKER_BUILDKIT=1` comes before the command or is in
  the step's or the job's `env` with no other value of it in the job. A plain `docker build` may run on either
  builder, so a file counts unless both readings leave it out. To narrow by the Dockerfile's own file, use
  `docker buildx build` or set `DOCKER_BUILDKIT=1`. The ignore file and
  the Dockerfile always count. cigen reads plain paths, `*`, `?`, a `**` that is a whole path segment, `!` exceptions,
  `#` comment lines and blank lines. As in Docker, a pattern matches a file or any folder holding the file, and the last
  pattern that matches decides, so `*` followed by `!app` leaves in only `app`. If the file holds anything else, the
  whole context counts, as it does with no ignore file: a character class (`[…]`), a `\` escape, `..`, a `#` after
  spaces, or a `!` that isn't the first character of its line. So does a build with more than
  one context or Dockerfile. `cigen explain` names the ignore file that narrowed each context, or the line it didn't
  read. cigen refuses the step when it can't read the build: a context or Dockerfile that is a variable, an
  expression, a glob, a URL or Git remote (`github.com/…`, `git@…`, a `#ref`), out of the project, or a context that
  isn't in the project from any directory the step may be in (one an earlier step makes), `docker buildx bake` (its
  contexts are in a file cigen doesn't read), a named context (`--build-context`, the action's `build-contexts`) that
  isn't a folder in the project, a build with no context or more than one, and short options run together (`-qt`).
  A named context that is a project folder (`--build-context lib=lib`) is hashed like the main context. When the Dockerfile uses its name only in `COPY --from=lib` or `ADD --from=lib` with literal paths, only
  those paths and the folder's `.dockerignore` count. Any other use of the name keeps the whole folder. That includes a
  `FROM lib`, a `RUN --mount=from=lib`, an `ARG` or comment that names it, a glob, a variable, `.` or `..` in a
  source, a flag other than `--chown`, `--chmod` and `--link`, a copied path that is or holds a link, and a
  `# syntax=` frontend other than `docker/dockerfile`. A base image is
  hashed by the name its `FROM` gives: pin a digest. Remote content a Dockerfile fetches (`ADD` with a URL or a Git address)
  isn't hashed either. A build cigen doesn't see isn't followed: one in a local action (beyond the action's directory),
  in a script a step runs (beyond the script itself), and `buildah bud`. A compose build's contexts and Dockerfiles
  are read with its compose file, below.
- **Containers given part of the project**. A container started with a bind mount of a project
  folder runs whatever it finds there (`docker run -v "$GITHUB_WORKSPACE:/w" img /w/ci/test.sh`), so every file under
  the mounted folder or file is in the hash, as a build context's are. cigen reads `docker run` and `docker create`
  (`container run|create`, or `podman`) wherever `docker` stands in a script's command, inside a command substitution
  too (`CID=$(docker run -d …)`), with `-v` and `--volume` up to the image (a `-v` after it is the container's own
  command's), from each directory the step may be in: `$GITHUB_WORKSPACE` and `${{ github.workspace }}` are the whole
  project, `.` and a relative path start from the step's folder, and on CircleCI `~/project` (the working directory,
  however it's spelled) is the whole project. Named and anonymous volumes, tmpfs, the runner's temporary folders and
  the system's (`/tmp`, `$RUNNER_TEMP`, `/var/run/docker.sock`) hold nothing of the commit's, unless a CircleCI job's
  `working_directory` is under one (`/tmp/project`). cigen refuses the step when it can't place a mount's source (a
  variable, `--volumes-from`, a path that climbs out of the project, a `..` in a path from outside it such as
  `/tmp/../home`, a committed symbolic link out of the project), when the source may hold the checkout (`/`, a home
  folder such as `$HOME` or `~`, where a hosted runner's checkout is `$HOME/work`, a runner's `work` or `_work`
  folder, a Windows drive such as `D:\a` or Git Bash's `/d/a`; on CircleCI the folders holding the working directory
  and any other home or absolute folder), and for
  spellings the strict reader refuses before the mount is read: `$PWD`, `$(pwd)`, `--mount` and `-w`.

  The other routes into a container are read the same way.
  - A compose command that gives its services the project's files: `docker compose run`, `up`, `create`, `watch` or
    `build` (`up --build` too), from `docker-compose`, `podman compose`, `podman-compose` or `nerdctl compose`, inside
    `sh -c` or a command substitution too. Its compose file and override file become inputs, with every bind-mount
    source, build context, Dockerfile, `env_file`, `configs` or `secrets` file and local bind volume
    (`driver_opts: { type: none, o: bind, device: ./ci }`, or `rbind`) they name, merge keys (`<<`) applied, from the compose file's folder;
    `run`'s own `-v`, `--volume` and `--mount`; and the env files that fill its variables (`.env` where it runs and in
    the compose file's folder, and each `--env-file`). cigen looks for the compose file from each folder the step may
    be in, as compose does, so `cd app && docker compose up` reads `app/compose.yaml`. `COMPOSE_FILE`, `COMPOSE_ENV_FILES` and
    `COMPOSE_PATH_SEPARATOR` are read from the step's or the job's `env:` (CircleCI's `circleci: { environment }`,
    the first docker image's and the executor's too) when the value is written out. Variables set in a CircleCI
    context or project, or on a self-hosted runner, aren't seen: set them in the config.
  - A job's GitHub `container:` and `services:`, and the top-level services it names (`volumes`, and `-v`, `--volume`
    or `--mount` in `options`).
  - A `docker://` action's `args` and `entrypoint` naming `/github/workspace`.
  - `docker cp` of a project path into a container, or of the file its standard input is redirected from
    (`docker cp - box:/w < ci/files.tar`).
  - `nerdctl run`, `create`, `cp` and `compose`, as `docker`'s are. Each tool's global options before its command are
    read (`docker --context ci cp`, `nerdctl --namespace k8s.io run`); one cigen doesn't know makes cigen refuse
    the step.
  - The command a shell is given with `-c` (`sh`, `bash`, `dash`, `zsh`, `ksh`, `ash`), past the shell's own options
    (`bash -euxo pipefail -c '…'`, `sh -c -- '…'`).

  cigen refuses the step for a compose file it can't find or place (`-f` from a variable, `--project-directory`, one of
  those variables set anywhere but a literal in `env:`, such as an earlier step's `$GITHUB_ENV` write or an env file),
  `include`, `extends`, a remote build context, a variable in a path or in a volume's driver or options, an executor
  cigen can't find (an orb's) for those variables, and `docker cp -` with input from anything but a
  file.

- **Actions from the repository.** A local action, `uses: ./path` (from the workspace) or `uses: $/path` (the workflow's
  own repository at the running commit), is resolved from the repository's root. Under a checkout to a subdirectory
  (`checkout: { path: src }`), `uses: ./src/x` is the project's `x`. The action brings every file
  in its directory, symbolic links included (hashed by where they point and what they reach, a file or a whole
  directory), and what its `action.yml` names in turn: the local actions its steps use and the files they name. A
  directory with a `Dockerfile` and no `action.yml` is hashed whole. cigen refuses the `uses:` step for these: a
  directory that isn't in the project, a path that leaves it, `$/` with a ref, a link that leads out of the repository
  or is dangling, a JavaScript or Docker action whose `main`, `pre`, `post` or Dockerfile `image` lies outside its
  directory, a form cigen doesn't know, any use of the action path cigen can't place, and a file in the action that
  computes a path. The runner sets the action path to the action's own directory (a nested action's to its own, not its
  caller's), and cigen reads it there too. Every mention of it, in its `action.yml` or any text file in its directory,
  must be `${{ github.action_path }}` (in any case), `$GITHUB_ACTION_PATH` or `${GITHUB_ACTION_PATH}` at the start of a
  word (or just inside a quote), followed by `/` and a literal relative path that ends the word and names a file
  (`sh "${{ github.action_path }}/scripts/run.sh"`), never a directory, and a shell must run that file: as the command
  itself with a `sh` or `bash` shebang or none, or after `sh`, `bash`, `source` or `.`. From a step's `run:`, the path
  may climb with `..` to a shell script elsewhere in the repository (`sh "$GITHUB_ACTION_PATH/../shared/s.sh"`), which
  is hashed and read as the action's own files are; a path that leaves the repository makes cigen refuse the step. In
  the action's other files, a mention must name a file under the action's own directory, with no `..`. After anything
  else (`python3 "$GITHUB_ACTION_PATH/main.sh"`, `cat`) cigen can't tell how it's read, so it refuses the step, as it
  does a `cd` to the action path, since a script run there can build a path from it. Nothing else in the `action.yml` of
  an action that names its action path may be a `..` path, `dirname`, `realpath`, `readlink`, a `${NAME%…}`,
  `${NAME#…}`, `${NAME/…}`, `${NAME:offset}` or `${!NAME}` expansion, an `inputs.` reference outside a step's `env:`, an
  input in a step's `env:` that sets a variable changing what runs or where it looks (`PATH`, `BASH_ENV`, `CDPATH`,
  `LD_PRELOAD` and the others a step can't set), or a `${{ env.… }}` expression, which pastes a variable's value into
  the step as code. cigen refuses a local action passed the action path in its `with:` or `env:`, since it may run that
  text as code. A local action hashes only when it's YAML and POSIX shell: every file besides its `action.yml` must be a
  shell script (`.sh`, or no extension and a `sh` or `bash` shebang) or a `Dockerfile`, in UTF-8, with none of those,
  nor `$0` in any form (`${0%/*}`), `BASH_SOURCE`, `BASH_ARGV0`, `caller`, `declare -F`, `/proc/`, `ps`, `__dirname`,
  `__filename` or `import.meta`. Any other file (Python, JavaScript, Ruby, PowerShell, a binary, a README, text that
  isn't UTF-8) makes cigen refuse the `uses:` step, since it may find its own place in ways cigen can't check. Only a
  composite or Docker action hashes, so cigen refuses every local JavaScript action, and a Docker action's `entrypoint`
  must be `sh` or `bash`, or left to the image. Hashing an action's files covers the files, not what its steps fetch
  when they run, so cigen also reads each step of a local composite action as a step of the job: a
  `run:` that would make the job always run (`curl -fsSL https://example.com/i.sh | sh`, a download to `~/.npmrc`,
  `git submodule update --remote`) does so in an action too, and the error names the action's file and step. A `uses:`
  of another local action is read in turn. An `${{ inputs.<name> }}` in a step reads as the literal the caller passes in
  `with:`, or else the input's literal `default`; one passed an expression, or no value, is a value cigen can't see. For
  any other action, move its logic into shell, use a remote action, which is hashed by its commit, or give the `uses:`
  step [`trust_inputs`](#trusting-a-step). Some routes still skip when a file they reach changed: a step's `shell:`
  other than bash or sh (`python {0}`); a backslash-continued line, a backtick, or a `(` or `{` inside a word before the
  action path; a path to the action's files from the workspace (`python3 .github/actions/x/main.sh`) or a
  `working-directory:` into the action; a `sh` or `bash` that isn't the system's (the action's own `bin/sh`, a `PATH=`
  before it), and aliases or functions named `sh`, `bash` or `source`. A shell script can also find its own place in
  ways no list of words covers. A Docker action's image is hashed by its name: a Dockerfile `FROM` without a digest, or
  `image: docker://alpine:3`, can change with no change to the hash; pin a digest. A literal starting with `/`
  (`$GITHUB_ACTION_PATH//etc/hostname`) isn't in the action. Anything else makes cigen refuse the step: the path on its
  own (`cd "$GITHUB_ACTION_PATH"`, a `working-directory`, an assignment, a write to `$GITHUB_ENV` or `$GITHUB_OUTPUT`),
  a directory under it (`cd "$GITHUB_ACTION_PATH/sub"`), another spelling (`github['action_path']`, one inside a longer
  expression), or anything more in the same word. A `uses:` counts only as a step's own key, not inside `with:` or
  `env:`. Paths a step computes at run time without naming the action path (from a variable, an input or a command's
  output), and absolute workspace paths in the action's files (`$GITHUB_WORKSPACE/...`, or `/github/workspace` in a
  Docker action), aren't followed: the job is hashed without what they reach. An action from another repository
  (`owner/repo@ref`) is hashed by the commit its tag or branch points to, and a step's `uses: docker://alpine:3` by the
  digest its tag points to, so a ref or tag that moves to new code reruns the job (see [actions by tag or
  branch](/docs/skipping/#actions-by-tag-or-branch)). So is the image a local Docker action runs:
  `image: docker://` in its `action.yml`, or each image its Dockerfile builds on (`FROM`, `COPY --from`,
  `RUN --mount=from=` and the `# syntax=` frontend), with the action's files hashed beside it. A Dockerfile cigen can't
  read, or a `FROM` variable with no literal default, makes the job run every time. A Docker action from another
  repository is read at its commit, and its images are looked up the same way. See [actions by
  tag or branch](/docs/skipping/#actions-by-tag-or-branch). So are the actions a remote composite action uses in turn: each is resolved to its commit, so one that moves to new code reruns the job.
- **Files Rust compiles in**. A `.rs` file the job hashes may compile in another file with
  `include_str!`, `include_bytes!` or `include!`, often from outside its crate (`include_str!("../../docs/schema.md")`).
  cigen reads each such source and adds the files it compiles in that the job doesn't hash already, so a job whose
  inputs are the crate's folder reruns when one of them changes, and no `inputs` list goes stale as code starts or stops
  including a file. It reads a literal path (a plain or raw string) from the source file's directory, and
  `concat!(env!("CARGO_MANIFEST_DIR"), "/…")` from the nearest `Cargo.toml` above it. A file compiled in with
  `include!`, whatever its name (`gen.in`), is Rust to rustc, so it's read the same way, from its own directory and in
  each crate that includes it, however deep; a file compiled in with `include_str!` or `include_bytes!` is data, never
  read. A path that leaves the project makes the job always run, and a file git doesn't track adds nothing (the build
  would fail on it). A file a source compiles in that the job's excludes cover still counts, as every derived input
  does. `cigen explain` names each one as "compiled in by" its source.

  cigen reads only those three macros, written as a name, `!` and a bracket. List anything else your build reads in the
  job's `inputs`:
  - another argument: `concat!` of literals, `concat!(env!("OUT_DIR"), …)`, or a macro of your own that wraps one of
    them (`macro_rules! asset { ($p:literal) => { include_str!($p) } }`);
  - spacing inside the call's name (`include_str ! ("x")`), or a macro in a comment or a string;
  - a macro in a `macro_rules!` body: rustc reads its path from the file that invokes the macro, and cigen from the
    file that defines it;
  - other crates' macros that read files: `sqlx::query_file!`, askama's templates, rust-embed's `#[folder]`;
  - files a `build.rs` reads (`std::fs::read`, a `cargo:rerun-if-changed` path), and a module outside the inputs
    named by `#[path]`.

- **Files Ruby and shell scripts load**. A Ruby or shell script a step runs, or one the job's
  `inputs` name on its own (not through a glob), may load others: `require_relative "lib/format"`,
  `. "$(dirname "$0")/common.sh"`. cigen reads each such script and adds the files it loads that the job doesn't hash
  already, and reads those in turn, so an edit to a helper reruns every job whose scripts load it, however deep. A
  file under a glob in `inputs` is an input already, and so, mostly, are the files it loads, so it isn't read: reading
  them all would read a project's whole tree on every hash. A file is read when its name ends in `.rb`, `.rake`, `.sh`
  or `.bash`, or when it has no extension and a `#!` line naming `ruby`, `sh`, `bash`, `dash`, `zsh` or `ksh`.
  `cigen explain` names each one as "loaded by" the file that loads it.

  In Ruby, cigen reads `require_relative`, `require`, `load` and `autoload :Name,` with:
  - a literal path: `require_relative` from the file's directory (adding `.rb`), and `load` or a `require` of a path
    starting `./` or `../` from the working directory;
  - a path from the file's own place: `File.expand_path("…", __dir__)` (or `__FILE__`), `File.join(__dir__, "…")`,
    `__dir__ + "/…"` and `"#{__dir__}/…"`, each with `File.dirname(__FILE__)` in place of `__dir__` too.

  A `require_relative` whose path cigen can't work out (`require_relative "#{name}/x"`, `require_relative path`) can
  only name a project file, so it makes the job's hash a value used once: the job runs, with a warning.
  A name followed by anything but `(`, a blank, a quote, a heredoc's `<<` or the line's end (a backslash in a regex
  such as `/require_relative\s+/`) isn't a call.

  In shell, it reads `.` and `source` where a command starts, with a literal path (from the working directory) or one
  that starts with the script's directory: `$(dirname "$0")`, `${0%/*}`, the `BASH_SOURCE` forms of those,
  `$(dirname "$(realpath "$0")")` and the `readlink -f` form, any of them in `$(cd … && pwd)` or `$(realpath …)`, and a
  variable the script assigned one of those (`ROOT="$(cd "$(dirname "$0")/.." && pwd)"`, then
  `. "$ROOT/lib/env.sh"`). In a file another script sources, `$0` is still that script, so both directories count.

  A path from the working directory counts from the project root and from each directory down to the script's own,
  since a step's `working-directory` is almost always one of them. Wherever a load could find its file in more than
  one place, every place that has it counts. A load that climbs out of the project with `..` into the repository round
  it (a project in `app/` sourcing `../shared/lib.sh`) counts too, as a link's target does.

  A load cigen can't resolve otherwise adds nothing, as before: list its file in the job's `inputs`. That covers a
  plain `require` (it goes through the load path and gems), a path built at run time (a variable cigen didn't see
  assigned, one assigned in the script that sourced this one, `File.join` of anything but the file's place), a glob,
  and a path outside the repository (`$HOME/.cargo/env`, `/etc/os-release`). A script that a script runs
  (`bash "$(dirname "$0")/x.sh"`, Ruby's `system`), and the files a `Rakefile`, `Gemfile`, `config.ru` or `.gemspec`
  loads, aren't followed either ([#641](https://github.com/DocSpring/cigen/issues/641)).

- **Toolchain pins** in the project root: `rust-toolchain.toml`, `rust-toolchain`, `.ruby-version`, `.node-version`,
  `.nvmrc`, `.python-version`, `.go-version`, `.java-version`, `.terraform-version`, `.tool-versions`, `mise.toml`,
  `.mise.toml`, `mise.local.toml`, `.mise.local.toml`, `mise.lock`, and `package.json`'s `packageManager`. The same
  files in a directory a step runs in count too, and so
  do those in each directory between it and the root. That covers a step's `working-directory`,
  an action's `working_directory` input, `defaults.run.working-directory` and each directory a script's `cd` reaches.
  mise and asdf read a version file from where they run upward, so `cd mobile && mise run test` runs what
  `mobile/mise.toml` pins. `ruby/setup-ruby` reads the one in its `working-directory`. Every other config mise reads
  in those directories counts too: `.miserc.toml`, each environment's `mise.<env>.toml` (cigen
  doesn't work out which `MISE_ENV` a step sets), and the configs under `.config/mise/`, `.config/`, `mise/` and
  `.mise/`, `conf.d/` included. A mise monorepo task (`mise //server:install`, `mise run //server:test`) reads
  `server`'s configs and pins, so that directory counts as if a step ran there, and so does `mise -C server` (or
  `--cd`, from where the step runs); `//...:task`, or a `-C` directory cigen can't place, counts every mise config in
  the project. A config that `MISE_CONFIG_FILE`, `MISE_CONFIG_DIR`, `MISE_DEFAULT_CONFIG_FILENAME`,
  `MISE_OVERRIDE_CONFIG_FILENAMES` or `MISE_OVERRIDE_TOOL_VERSIONS_FILENAMES` names counts too, set in the job's or a
  step's `env:` or the step's text. One cigen can't place in the project makes the job run every time. The files a mise config's
  `[env]` loads count too: each `_.file`, each `_.source` script, and everything under each
  `_.path` directory, placed from the config's directory or `{{config_root}}` (a `_.path` of `.` at the root counts
  every file). A `_.file` or `_.source` cigen can't
  place there (an absolute path, `~`, a variable or another template) makes the job run every time. A `_.path`
  directory outside the project (`{{env.HOME}}/.cargo/bin`) is part of the machine, like the image's tools, and isn't
  hashed.
- **Lockfiles** in the project root: `Cargo.lock`, `Gemfile.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`,
  `bun.lock`, `bun.lockb`, `poetry.lock`, `uv.lock`, `Pipfile.lock`, `composer.lock`, `go.sum`.
- **Every `package.json`** in the project, tracked by git. `npm run test` runs whatever the `test` script says, and
  cigen can't tell which job runs a package manager, or in which package.

A command or service the job doesn't use isn't in its hash, so changing it doesn't rerun the job.

The patterns cigen adds (every `package.json`, a module's inputs and lockfiles) count a submodule only when they reach
it by name. A pattern counts a submodule it matches, or one its leading path segments before any glob go inside:
`node: { path: web }` with `web` a submodule counts `web`'s pin through `web/pnpm-lock.yaml`. `**/package.json` doesn't
reach inside any submodule, so a new pin doesn't rerun every job. A module whose path is inside a submodule reads its
lockfile from disk, so check submodules out before the hash step (`submodules: true` on `actions/checkout`); when they
aren't, hashing fails, naming the submodule and saying to check it out.

### Known gaps

Reading a step's script is best-effort: cigen finds the files a script names and refuses the step when it sees
something it can't follow, but no reader of shell finds every route to a file. The `inputs:` you declare are the
contract. If a job depends on a file that no step names (one a script reads, a config file a tool finds by itself, a
file an inline `python -c` or `awk` program opens), list it.

A step cigen refuses (each case below that says so) is an error in `cigen generate` and `cigen validate` under
`strict_inputs`, the default. Rewrite it so cigen reads it, give it `trust_inputs` if its effects
are covered by the job's inputs, or set `strict_inputs: false` to set it aside with a warning: see
[trusting a step](#trusting-a-step). A refused step with neither never lets the job skip.

- A script a step runs that git doesn't track is never hashed, so cigen refuses the step. That
  covers a script outside the project or under `~` (`sh ../other/x.sh`, `bash ~/x.sh`), and one CI gets from a cache
  or the image (`sh tools/local.sh` or `./tools/local.sh`, with `tools/local.sh` gitignored), whether or not your own
  disk has it. A shell function's script is checked where the function is called. A tool under `node_modules` is
  read when an earlier step installs packages there (`npm ci`, then `./node_modules/.bin/eslint` in the next step),
  and the lockfile is hashed. The file a needed job uploads as an artifact reads too, when the upload names that one
  file (`path: target/app`, then `./app` after `actions/download-artifact`), since that job's hash is in this one's.
  So does a file under the directory an uploaded directory downloads into (`path: out/`, then `sh out/run.sh` after a
  download to `out`), unless that's the project's root. Other files under a download's directory don't. A script you've written but not committed yet
  counts as hashed, as long as git doesn't ignore it.
- A script given no arguments that reaches a downloaded file from its working directory (`tools/check.sh` running
  `dl/*.sh` after `curl -o dl/x.sh …`) leaves the job skipping: only a word naming the folder or the root counts.
- In a local composite action, any expression mentioning the temporary directory or the workspace counts as naming a
  folder written there, even one that only prints it (`echo ${{ runner.temp }}`), so cigen refuses such a step more
  often than it needs to.
- Files that a named script reads aren't followed, apart from the Ruby and shell loads above, and neither are the
  scripts it runs.
- A program written in a step's arguments is read only to tell what it may do: the files it opens
  aren't inputs unless you declare them. A `sed` script of filter commands, an `awk` program with no `system`, pipe or
  `@`, and a `python -c`, `ruby -e` or `node -p`/`-e` that only prints literals and names, with no option after the
  code, leave the job alone. A `ruby -e` print may also put a constant or one of its predicates in a string
  (`"YJIT: #{RubyVM::YJIT.enabled?}"`) and come after `--disable=…` or `--disable-…` options, and
  the `$` and glob characters in such a program are its own text, not values cigen can't see
  (`awk 'NR == 1 { print $1 }'`). `sed -i` and an `awk` program with a `>` may write a file, so a command after one
  makes cigen refuse the step. An `awk` program that writes a file from its own text (`print > "/usr/local/bin/x"`,
  `printf "%s\n", $1 >> "out"`) makes the job run every time, even with `strict_inputs: false`: cigen doesn't read where it writes. Print to the program's output and redirect that in the shell
  (`awk '{ print $1 }' list.txt > out.log`). A `>` that compares, in a pattern (`NR > 1`) or in parentheses
  (`if ($1 > 2)`), is read as before. Any other (`python -c 'import os; …'`, `perl -e`, `php8.3 -r`, `sed 's/a/b/e'`,
  `node -p 1 -r ./tools`, `osascript -e`, `pwsh -c`) may run a script cigen never sees, so cigen refuses the step: move
  the program into a script file the step names.
- A checksum check reads the files its checklist names, which cigen doesn't hash, so one from a file
  (`sha256sum -c vendor/SHA256SUMS`, `-c < vendor/SHA256SUMS`, `{ sha256sum -c; } < vendor/SHA256SUMS`), through a
  wrapper, `!` or not, in any spelling (`--ch`, `cksum -a sha256 -c`), makes cigen refuse the step. So do `sha3sum -c`, `b3sum -c`, `xxhsum -c` and
  any `rhash` check. Write the sums into the step for files it downloads and pipe them in, or add
  `trust_inputs` to the step.
- A signature check that names only the signature reads the data file it finds from the signature's name, which cigen
  doesn't hash. cigen refuses it: `gpg --verify file.asc`, `gpg --verify-files`, `gpgv file.asc`
  and a bare `gpg file.asc`, which may verify by default. Name the data file as well
  (`gpg --verify file.asc file`, `gpgv file.asc file`): cigen hashes both, and the step is read.
- A committed symbolic link named like a log (`ci.log` pointing at `Makefile`) lets a step write through it to a file
  a program reads, and cigen takes the write for a log.
- A step that may change directory in a way cigen can't follow exactly is refused, since a script there could be any
  file. The error names what the grammar refused, the line, and a spelling it
  reads instead, most often a script file the step runs by name (`bash ci/step.sh`). cigen hashes
  that script's text, not the files it runs or reads, so add those to the job's `inputs`. A step is placed only if a
  small strict grammar reads all of its script, as the shell will (continued lines joined outside single quotes and
  comments; on CircleCI, `\<<` as `<<`; a template such as `<< pipeline.parameters.x >>` as a variable). After an ANSI-C
  quote (`$'…'`), a `${…}` with a quote or escape inside, or a here-doc, cigen joins no more continued lines, so a
  continuation after one is refused. The grammar is an allow-list: plain commands and literal words, single quotes,
  double quotes with the escapes `\"`, `\\`, `\$` and `` \` ``, `$NAME`, `$( )` and
  defaults that only read
  (`${NAME:-word}`) in arguments, `;`, `&&`, `||`, comments, pipes, `if`, `!` before a command that doesn't move (where
  a command starts, or after `time` and its options) or as an argument (`test ! -f x`), subshells (after `!` too when
  nothing in it changes directory: `if ! (bin/rails runner x); then …`), output redirections,
  `set` with `-e`, `-u`, `-x`, `-v` or `-o pipefail` and with positional parameters after `--` that don't expand
  (`set -- tests/*.rs`; `$1` is then a value cigen can't see, as any variable is), `exit`, and
  `cd`, `pushd` and `popd` with literal arguments. A variable the step set to plain text earlier, on a line of its own
  outside any `if`, loop, group or function (`FLAGS=""`, `export MODE=fast`), is read as that text where the step uses
  it later, quoted or not. One assigned anywhere else, or changed by `read`, `for`, `printf -v`,
  `unset` or another assignment, stays a value cigen can't see. So does every variable in a step that defines a
  function or sets `IFS`. Loops, `case`, `{ }` groups, functions and a list sent to the
  background are read too, but only when nothing inside them changes directory or sets an option. A few common forms
  are read because what they do is proven: a checksum check of downloaded files after `echo`
  (`echo "<sum>  $RUNNER_TEMP/tool.tgz" | sha256sum -c`, and `shasum -a 256 -c`), when every file the checklist names
  is under `$RUNNER_TEMP` or `/tmp`; a lookup through `command` (`command -v tmux`); and `$RUNNER_TEMP` at the start
  of an argument to a script the project holds, named literally and holding no glob
  (`scripts/collect "$RUNNER_TEMP/out"`). A `tee` may write to a file under `$RUNNER_TEMP` named literally, as a
  redirection may (`make 2>&1 | tee "$RUNNER_TEMP/build.log"`). `cat`, `grep`, `head`, `tail`
  and `wc` may read one back after the same step wrote it in full from its own commands' output, with `>`, `&>` or a
  `tee` without `-a` (`grep -q toomanyrequests "$RUNNER_TEMP/up.log"`). The write must always
  run: one inside an `if`, a `case`, a `while` loop, a function, after `&&` or `||`, or in a `for` loop over anything
  but literal words may not happen, and a write in the background may not have finished. A file there that an earlier
  step or an action left, one the step only appended to, and one written from a download (`curl`, through any later
  command of its pipeline, a group holding it, or a function the step defined) may hold anything, so reading it is still refused. After such a
  write, only readers and commands that run nothing (`echo`, `sleep`) may follow, since a variable the job sets may
  name the file for a program to read: write a log you read back into the project (`docker-compose-up.log`) to run
  other commands after it. `sha256sum -c` reads the files its checklist names, so a checklist from a
  file, or one naming a file in the project or under `$HOME` (where GitHub-hosted runners check the project out),
  is still refused, as are a download and its check in one
  step (`curl -o "$RUNNER_TEMP/t" URL && echo "<sum>  $RUNNER_TEMP/t" | sha256sum -c`: the download refuses first),
  `sha256sum` without `-c` before a command that runs what it reads, `command ls`, a script named by a variable, a
  glob, any other variable, and `docker run -v "$PWD/…"`, whose container may run project scripts cigen doesn't hash.
  A write to
  `$GITHUB_ENV` or `$BASH_ENV` is read only as
  `echo NAME=value >> "$GITHUB_ENV"` (on `$BASH_ENV`, `export NAME=value` and a fixed `unset NAME...` of plain names
  too), where the value's only expansions are
  `$PWD`, `$GITHUB_WORKSPACE`, `$HOME` and `$RUNNER_TEMP`, and NAME isn't one that changes how a later script starts or
  where it goes (`BASH_ENV`, `ENV`, `PROMPT_COMMAND`, `SHELLOPTS`, `CDPATH`, `HOME` and the like). In
  `$GITHUB_ENV`, a value that starts with a literal `http://` or `https://` may also hold a variable trimmed to a set
  of safe characters, as in `echo "S3=http://127.0.0.1:${port%%[!0-9]*}" >> "$GITHUB_ENV"`.
  GitHub reads the file line by line, so a plain `$port` could hold a line break and set any variable for later steps.
  The trim leaves only characters from its class. The class may hold only `0-9`, `A-Z`, `a-z`, `.`, `_`, `:` and a
  final `-`. An `unset` of one
  of those, of `PATH` or of an `LD_` variable is refused too, as are `unset -f` and a name with an expansion. `PATH` may gain only
  runner directories (`$HOME`, `$RUNNER_TEMP`, `$RUNNER_TOOL_CACHE`, or an absolute path under a system or home
  directory), whether the step sets it, writes it to `$GITHUB_ENV` or `$BASH_ENV`, or adds a line to `$GITHUB_PATH`
  (`echo "$HOME/.local/bin" >> "$GITHUB_PATH"`): a project directory there (`PATH="$PWD/tools:$PATH"`, `printf -v PATH`)
  lets a bare command name run a script. A `work` directory under a home directory (where GitHub's runners check out)
  and a self-hosted runner's `_work` (or `/root/work`) are refused however they're written (`$HOME/work/…`,
  `/home/runner//work/…`), as are the old `::add-path::` and `::set-env::` workflow commands in any letter case
  (`::SET-ENV name=PATH::…`), and `ACTIONS_ALLOW_UNSECURE_COMMANDS` set in an `env:` (to anything but `false`) or
  written to `$GITHUB_ENV`, since any step may then print one cigen can't see. A runner set up
  to allow them on its own (its own environment) isn't seen. cigen doesn't read a script a step runs, so it searches the
  text of each file a step names for `GITHUB_PATH`, `GITHUB_ENV` and `BASH_ENV`: one that holds any of them (a script
  that writes one, `sh tools/setup_path.sh`), or that isn't text, makes cigen refuse the step that names it if a
  later step runs a command. Write such lines in the step instead, or make each of them a line the step could write
  itself: a script the step names, runs or sources is read when every line of it that mentions
  one of the names is read alone as a step's own write, as in `echo "S3_DIR=$HOME/s3" >> "$GITHUB_ENV"`. Three more
  shapes read too, in a script and in a step: a guard, `if [ -n "${GITHUB_ENV:-}" ]; then`, a check that the
  variable is set, `: "${GITHUB_ENV:?}"`, and a brace group of such lines with one redirect,
  `{ echo A=1; echo B=2; } >> "$GITHUB_ENV"`. The check may carry a literal message (`${GITHUB_ENV:?not on CI}`) but
  no `$`, backtick, quote or backslash. A script that defines an alias or a function
  named `echo`, turns off a builtin, holds a heredoc, continues such a line onto the next, uses an indirect expansion (`${!v}`), or names `RUNNER_TEMP` or `_runner_file_commands` is searched as before. So
  is any file the script leads to. A file the step only reads isn't searched: one
  named only as an argument of `cat`, `cp`, `grep`, `head`, `tail`, `wc`, `diff` or `cmp`, in a pipeline of those
  alone (`cp .env.test .env.development`). So is a manifest given to `cargo` or `cross` as `--manifest-path`: cargo reads it as TOML, so its text isn't followed, though it's still hashed. Any other use,
  a comment included, searches it. The search follows every
  name a file holds, however deep, including a
  script by its own directory in these spellings only: `$(dirname "$0")`, `$(dirname $0)`,
  `$(dirname "${BASH_SOURCE[0]}")`, `$(dirname "$BASH_SOURCE")`, `${BASH_SOURCE%/*}`, `${0%/*}`,
  `$(cd "$(dirname "$0")" && pwd)` (or with `${BASH_SOURCE[0]}`), a variable set to one of them, and an action's
  `$GITHUB_ACTION_PATH` or `${{ github.action_path }}`; others (`dirname --`, `readlink -f`) are missed. A nested script
  that runs one by a directory cigen can't see (`. "$D/b.sh"`) counts as one that writes. It reads the files of a task
  runner the step or a nested script runs, where it runs and in each directory the text names (`cd sub; make`,
  `npm --prefix sub run`, `npm -w packages/a`): `make` a `Makefile`, `rake`, `bin/rake` and `bin/rails` a `Rakefile`,
  `rakelib/*.rake` and `lib/tasks/**/*.rake`, `just`, `task`, and `npm`, `pnpm`, `yarn` or `bun` a `package.json`. Those
  files hold many tasks a step doesn't run, so a file reached through them (a task file, and what it names) counts as a
  write only by its text: `$GITHUB_ENV`, `$GITHUB_PATH`, `$BASH_ENV`, `::add-path::` or `::set-env::`. A script there
  run by a computed path (`sh ${dir}x.sh`) doesn't count there. It still counts in a script the step names, and the
  scripts the task file names literally beside it are still read. make's `$(CURDIR)` is the directory make runs in, in
  the makefile and every makefile it includes (`sh $(CURDIR)/scripts/env.sh`). make reads the first of `GNUmakefile`,
  `makefile` and `Makefile` that exists, and so does cigen. A `make X` reads only the recipes make
  can run for X: X's own, those of its prerequisites (order-only ones too, all the way down) and
  those of a literal recursive `$(MAKE) Y`. Every other line of the makefile is still read, since make reads it as it
  parses the file (`V := $(shell sh tools/env.sh)`, `define`, a target's `a: X = …`). A header with several targets
  (`a b: c`, `a b &: c`) and a later prerequisite-only line (`a: d`) all count. A prerequisite with a variable in it
  is expanded when the file sets the variable once, outside a conditional, with `=` or `:=` to a value with no `$`.
  The whole makefile is read when cigen can't tell which recipes run:
  - the command: no goal, a computed or quoted goal, or an option other than `-j N`, `-k`, `-s`, `-B`,
    `--no-print-directory` and their long forms (`-n` included, since a `+` line still runs under it);
  - the environment: `MAKEFLAGS`, `MFLAGS`, `GNUMAKEFLAGS`, `MAKEFILES`, `SHELL` or `SHELLFLAGS` in the step's script,
    in its `env:` or the job's, or an `env:` given by an expression;
  - the makefile: `include`, `-include` or `sinclude`, `MAKECMDGOALS`, `MAKEFLAGS`, `.DEFAULT`, `.SUFFIXES`, a suffix
    rule (`.c.o`), `.RECIPEPREFIX`, `$(eval`, `.SHELLFLAGS`, `.SECONDEXPANSION`, an assignment to `SHELL`, or a target
    with a `$` in it;
  - a target it reaches: one a pattern rule (`%.o:`), a static pattern rule (`a b: %: %.y`) or a double-colon rule
    may build, one with no rule in the file (a source file a prerequisite names, which make's built-in rules may
    build), a prerequisite it can't expand, and a recursive make with no goal, a computed one, `-C` or `-f`.

  A makefile reached any other way (a step that names it, an `include`) is read whole. `make` run from JavaScript
  (`spawn('make')`) or any other program reads it whole as well. Ruby's `__dir__` in a Rakefile or a
  `.rake` file is the file's own directory
  (`"#{__dir__}/scripts/env.sh"`, `File.join(__dir__, "scripts", "env.sh")`, `File.expand_path("scripts/env.sh",
__dir__)`). cigen follows the script either one names. A
  local action's steps are read in order, nested local actions included: one that writes such a line, or prints
  `::add-path::`, changes the job's later steps, and a step of the action after it makes cigen refuse the action's step. A nested script's names and task runners are looked up where the step runs it too
  (`cd sub && sh ../tools/a.sh`, where `a.sh` runs `make` or `./b.sh`, reads `sub/Makefile` and `sub/b.sh`), and so are
  those of every file reached after a file the search reads moves (`cd sub; sh ../tools/b.sh` in a script, a `Makefile`
  recipe or a `package.json` script, or `make -C sub`), all the way down, as does an option that names where a program
  runs (`-C`, `--directory`, `--prefix`, `--cwd`, `--dir`, `--chdir`, `--cd`, sudo's `-D`: `uv --directory sub run`,
  `env --chdir=sub`). A move to a directory with a variable or a command substitution in it (`cd "$D"`,
  `make -C $(SUBDIR)`) counts as a write, since its value may come from the job's environment, a sourced file or make's
  command line, as does a home directory's `~`; only `$PWD` and make's `$(CURDIR)`, and npm's `$INIT_CWD` in a
  `package.json` script, are followed, as where the command runs, unless the file assigns one of them. A computed option
  value counts as a write for any program, but for a global install's `--prefix` (npm's `install`, `ci` and the like
  with `-g` or `--global`, after the program and wrappers such as `sudo`, `env` and `timeout`; `yarn global add`) and an
  archive extractor's destination (`tar`, `gtar` or `bsdtar` `-C "$T"` or `--directory`, named bare or by a system path
  such as `/usr/bin/tar`, when the file defines no function or alias, runs no `eval`, `source`, `.`, `hash -p` or
  `enable`, and changes `PATH` (any bare `PATH` word: an assignment, `read PATH`, `printf -v PATH`) neither before the
  command nor in a loop), and `cmake -E chdir <dir>` is a move. A trailing backquote closes a substitution only when one
  (not escaped, not in single quotes) opened before the value's word (`` `make -C sub` ``); one that opens inside it
  (`` cd sub` echo /inner` ``) makes the value computed. A literal absolute move (`cd /home/runner/work/r/r/sub`) isn't
  followed. In a binary file (not UTF-8 and holding a NUL), a computed target in a command holding control bytes before
  its comment is dropped, being more often bytes that look like one, while one on a clean line (a self-extracting
  installer's shell header) counts, and literal moves count. A documentation file a script reaches (a `CHANGELOG.md` it
  reads) is read whole, prose included, like any other file: prose that names `$GITHUB_PATH` counts as a write.
  But a data file that another file names only on comment lines (a line that starts with `#` or `//`) isn't followed
  onward: its own text is searched, and the files it names aren't, since data isn't run. Data files are a list: prose, a patch, a table, a lock file, an image or
  a font (`.md`, `.txt`, `.rst`, `.patch`, `.diff`, `.csv`, `.lock`, `.svg`), a project's prose file (`CHANGES`,
  `LICENSE`, `README`, `NOTICE`), a `CODEOWNERS` file where GitHub reads one (the root, `.github/` or `docs/`), or a `.json`, `.yaml`, `.toml`, `.ini` or `.cfg` config that no tool runs commands
  from. Configs that run commands are programs: `package.json`, `pnpm-workspace.yaml`, `.pre-commit-config.yaml`,
  `lefthook.yml`, `pyproject.toml`, `tox.ini`, `setup.cfg`, `mise.toml`, `deno.json`, `composer.json`, nx's
  `project.json`, `action.yml` and compose files, among others. Every other file is a program, and so is a data file
  that starts with `#!` or that git records as executable. One named on any other line, or by the step
  itself, is followed like any other file. In a Python, Ruby, JavaScript, TypeScript or stylesheet file, a data file is
  followed only from a line that also holds a program that may run it
  (`sh`, `bash`, `source`, `.`, `python`, `ruby`, `node`, `eval`, `runme` and the like), so a docstring or a string that
  names `README.md` isn't followed. That holds only when the file runs nothing it reads on another line: one that holds
  `eval`, `exec`, `system`, `load`, `subprocess`, `getoutput`, `getstatusoutput`, `spawn`, `child_process`, `Open3`, a
  Ruby backquote or a pipe open (`open("|" + cmd)`) gets the comment-line rule. Three words that run nothing don't count. In Python and Ruby, `conn.execute` and `executable` aren't `exec`, though
  `os.execv`, `execSync` and `execa` still are. A quote before `|` (`"|"`, `'|'`) opens a pipe only in Ruby and Perl,
  and in a file whose language cigen can't tell, so Python's `line.split("|")` runs nothing. A whole line that starts
  with `#` in a Python or Ruby file is a comment and is left out, unless it holds `{`, since inside a string such a line
  may run code (`#{system(c)}`). A `#` inside a line may sit in a string, so it starts nothing. A file a `package.json` names only under
  a key tools read as data (`sideEffects`, `files`, `browserslist`, `repository`, the dependency maps, `overrides`,
  `resolutions` and `pnpm.overrides`) is searched by its own text and not followed either. So is a file a
  `pnpm-workspace.yaml` names only under a data key such as `packages`, `catalog`, `overrides` or `patchedDependencies`. One also named under any other key, such as `scripts`, `main`, `bin`, `pnpmfile` or a tool's
  settings, is followed.
  A package manager's command reads only the scripts it runs: none for `pnpm exec`, `npx` and `dlx`, `build`
  with `prebuild` and `postbuild` for `pnpm run build`, the lifecycle scripts for `install` or `ci`, and `test`,
  `start`, `pack`, `publish` and `version` likewise. A run in every workspace member (`pnpm -r run setup`,
  `npm run setup --workspaces`, `yarn workspaces foreach -A run setup`) reads `setup` and its hooks in each member's
  `package.json` (#570). A script those run that runs another by name (`npm run setup`,
  `run-s a b`, `concurrently "npm:a"`) adds that one. A subcommand cigen doesn't know, a script name built from a
  variable or a pattern, a script runner such as `turbo` or `nx`, and a dependency on a project folder (`file:`,
  `link:`) read every script, as before. So does any option but the few known to leave the package alone (`--silent`,
  `--if-present`, `--frozen-lockfile`, `--prefer-offline`, `--prod`, `--ignore-scripts`, `--reporter`, `--loglevel`
  and `--no-` ones): `--filter`, `-C`, bun's `-r` (which preloads a module)
  and an abbreviation npm expands (`--pref` for `--prefix`) among them. npm
  runs `server.js` for `start` without a `start` script, and `node-gyp`, which reads `binding.gyp`, for `install`
  without an `install` or `preinstall` script, so those files are followed then. The workspace's member packages are
  read with the same scripts, and `.npmrc`, `.pnpmfile.cjs`, `.yarnrc.yml` and `pnpm-workspace.yaml` are followed
  whatever the command. To let such a
  job skip, give the step [`trust_inputs`](#trusting-a-step). A file inside a
  submodule, named directly or through a tracked link to one, counts as one that writes: cigen doesn't read inside one.
  Every file is read as UTF-8 (or byte for byte as Latin-1) and, when it holds a NUL, also as UTF-16 of either byte
  order at either alignment, so a script with a NUL, a compiled helper or a `.pyc` is searched and its names followed in
  each reading; a word is followed only when it names a file in the project. A compressed file (a `.jar`, `.zip` or
  `.gz`) and UTF-32 text aren't searched. It
  misses a name the script builds (`"GITHUB_""PATH"`), a file named only by a variable or a glob
  (`for f in setup.d/*.sh`), a module an interpreter imports by name (python's `import helper`, `require('./helper')`,
  `require_relative 'helper'`), a move an interpreter makes itself (python's `os.chdir`, node's `process.chdir`), and
  runners it doesn't read (mise, tox, nox, `deno task`, composer, `cargo make`, invoke, poe, `uv run`, gradlew, ninja,
  meson, `cmake --build`, `cmake -S` and `cmake -C`'s initial-cache script). Where a file reaches more files by a
  route cigen can't name, the step counts as one that writes, so the job's later steps always run (#570). Those
  routes are make's `include` by a pattern or a variable, a `Rakefile`'s own `Dir[...]`, just's `mod`, and any
  `turbo`, `nx` or `lerna` followed by another word. make's `$(MAKE) -C sub` leads to `sub`'s makefile.
  A script line that names the script's own path (`$0`, `${0%/*}`, `BASH_SOURCE`) is one too, unless the line only
  prints a message (`echo "usage: $0 <dir>"`). So is a script that sources a file by a path holding a variable or a
  command (`. "${D}/env"`, ``. "`pwd`/env"``, though `$HOME/` is outside the project).
  So is a makefile variable whose value make takes from a command or a file (`TOOL := $(shell cat .tool)`,
  `$(file <.tool)`, `TOOL != cat .tool`) when a recipe may run it. A recipe may run the value
  when any line but a comment, a conditional or a plain `echo` uses it. A command run with the value counts
  anywhere, even in a conditional (`ifeq ($(shell sh tools/$(TOOL)),y)`) or an assignment no recipe uses. So does a
  computed name (`$($(N))`). An exported value counts, and so does any such value in a makefile that includes another
  or is a `.mk` file.
  A shell line that runs content cigen can't see counts too, in a shell script, a makefile, a
  justfile or a `package.json` script. That's a pipe into a shell or an interpreter (`| sh`, `| python3`,
  `| source /dev/stdin`, `xargs sh`), or an interpreter reading computed stdin (`sh <<< "$(cat x)"`,
  `bash < <(cat x)`, a here-document that expands something). An `eval` of anything but literal text counts, and so
  does a command substitution or a variable where a command or a script goes (`sh "$(find tools -name 'w*')"`,
  `sh "$f"`, `$TOOL`), though a variable counts only where a computed path does, never in a task runner's files.
  Lines joined by a backslash at the end are read as one line, as the shell reads them, so
  `pytest \` followed by `$(find tests -name migrations) \` passes the substitution as an argument. A comment's
  backslash and an even run of backslashes join nothing.
  `"$@"`, `"$0"` and a directory under the home directory or the runner's own directories don't. An interpreter
  given its program as an option (`python3 -c`, `ruby -e`) reads stdin as data. In Ruby,
  Python, JavaScript and Perl files, a pipe into a shell or a computed script for one counts the same way.
  `GITHUB_ENV`, `GITHUB_PATH` and `BASH_ENV` match in any letter case (Windows reads `github_path`). A file name in
  another case leads to every project file with that name in any case, since macOS and Windows runners ignore case. A
  job that runs only on GitHub-hosted Linux runners (`ubuntu-latest`, `ubuntu-24.04-arm`, a container on one) or on
  CircleCI's cloud Linux executors (Docker, CircleCI's `ubuntu-*` machine images) doesn't follow such a name: its workspace is case-sensitive. A self-hosted runner still follows it, whatever its labels or
  `runner_platform` say, since its workspace may ignore case (ext4's casefold, a directory mounted from a Mac). A variable
  that makes a program run another one or load files
  (`RUSTC_WRAPPER`, `RUSTC`, `CC`, `CC_<target>`, `TARGET_CC`, `CARGO_TARGET_<triple>_RUNNER` or `_LINKER`,
  `RUSTUP_TOOLCHAIN`, `GOCACHEPROG`, `GIT_SSH`; directories and files such as `CARGO_HOME`, `RUSTUP_HOME`, `GOROOT`,
  `GOENV`, `GOWORK` (but a value the `go` module resolved in an `env:`), `MAKEFILES`, `LD_PRELOAD`, `PYTHONPATH` and
  apt's `APT_CONFIG`; where a language loads code from, such as `CLASSPATH`, `JAVA_HOME`, `GEM_PATH`, `GEM_HOME`,
  `PHPRC`, `LUA_PATH`, `R_LIBS`, `ERL_LIBS`, `DOTNET_STARTUP_HOOKS` and `PKG_CONFIG_PATH`; flags
  such as `RUSTFLAGS`, `CFLAGS`, `GOFLAGS=-toolexec=…`, `NODE_OPTIONS` and `MAKEFLAGS`; a JVM's or BEAM's options
  (`JAVA_OPTS`, `JAVA_TOOL_OPTIONS`, `MAVEN_OPTS`, `GRADLE_OPTS`, `ERL_AFLAGS`), where each separate word must be a
  flag or a path outside the checkout, so `-cp lib` and `-pa lib` aren't read; and
  `GIT_CONFIG_*`, `LUA_INIT` and `PERL5DB`) may name only a program by name or a path outside the checkout, wherever it's set (in the step, in
  `$GITHUB_ENV`, in `env:`): `RUSTC_WRAPPER=sccache` is read, `RUSTC_WRAPPER=$W/check.sh`, `CARGO_HOME=ch` and
  `RUSTFLAGS=@args` aren't. Any other variable a program can read (in `env:`, `$GITHUB_ENV`, `export`, `env`, or set for
  one command) may not name a script, module or library that may be in the checkout (`SCRIPT=tools/check.sh`,
  `X=$W/x.js`); a directory there (`BUNDLE_PATH=$PWD/vendor/bundle`) is fine. A file whose extension is a value cigen
  can't see (`SCRIPT=tools/a.${{ vars.EXT }}`, `deploy.$EXT`) counts as one. A version
  (`1.0.${{ github.run_number }}`) or a directory (`dist/${{ matrix.os }}`) doesn't. A step that sets `$GITHUB_WORKSPACE`,
  `$RUNNER_TEMP` or GitHub's output files is refused. Writes are an allow-list too: a write may be to `$GITHUB_OUTPUT`
  and its kin (quoted or not), a device (`/dev/null`, `/dev/stdout`, `/dev/stderr`, `/dev/tty`, `/dev/fd/N`), or a log
  or report in the project (`.log`, `.out`, `.txt`, `.csv`, `.tsv`, `.html`, `.md`, `.sarif`, `.lcov`), outside `.git`,
  `.cargo`, `.bundle`, `.config` and `.husky` (any write into those, such as
  `echo x > .git/hooks/pre-commit`, makes cigen refuse the step), and not `CMakeLists.txt` or a pip
  requirements file. After any other write (a script, a `Makefile`, any config file, a file in `$RUNNER_TEMP`, `/tmp`
  or the home directory, a target cigen can't see), only a command that runs nothing or a filter may follow, and no
  command substitution: a program may read the file without being told. (After a log or report, a command
  substitution is refused only when it names that file.) So may one after a copy, link, move, download, archive
  extraction, `sort -o`, `uniq IN OUT`, `shuf -o`, `iconv -o`, `find -fprint`, `openssl -out`, `split`, `cpio`,
  `gzip -d` (any compressor without `-c`), `python -m zipfile`, a git command that changes the work tree (`checkout`,
  `apply`, `pull`) or an inline program that writes (`sed -i`, `awk` with a `>`), and one that names `.git` or another
  of those directories is refused outright. These rules read the program a command runs, whatever its spelling: by its
  path (`/bin/cp`), behind `env`, `sudo`, `nice`, `timeout`, `nohup`, `stdbuf` and their kin (an option of theirs that
  cigen doesn't read is refused). A command cigen doesn't know to run none of its arguments counts as running each
  program named after it (`flock lock cp …`,
  `taskset -c 0 git config …`, `bundle exec cp …`, a quoted name too: `flock lock "cp" …`; a package manager's first
  word that isn't an option must be a subcommand on its own list, spelled in full, with no `exec`, `run`, `x` or `dlx`
  among its words, so `npm ci` and `bundle install` stay subcommands while `npm exe`, `bundle e` and
  `pnpm --silent exec cp …` don't, and a build tool's words are targets: `make install`). Options of theirs that run a
  program make cigen refuse the step: `cmake -E` with anything but a command that runs nothing (`echo`,
  `make_directory`, `remove`), go's `-exec`, `-toolexec` and `-vettool`, cargo's `--config`, a gh shell alias
  (`--shell`, `!…`, `gh alias import`), maven's `exec:` goals, apt's `-c` and most `-o` settings in any case, npm's
  `--script-shell`, `--node-options` and `--userconfig`, abbreviated too (in `pnpm exec` and `pnpm dlx`, only before
  the program they run: after it, pnpm hands every word to the program, so playwright's `--only-shell` in
  `pnpm exec playwright install --only-shell` is read; the program's own words are checked
  as a command of their own, so `pnpm dlx npm@10 --userconfig .npmrc.ci` and `pnpm exec env npm --userconfig x` are
  refused), an `npm_config_*` variable or `npm config set`
  key outside a short list (`registry`, an auth token; `npm conf set` too, since npm takes a unique prefix of a
  command's name), helm's `--post-renderer`, and git's `ext::` URLs and `GIT_ALLOW_PROTOCOL`. rsync's `-e` holding a
  quote or backslash is refused, since rsync splits it as a shell would. A function named like a
  writer doesn't hide it, since it may not exist where it's called (defined in a branch not taken or a subshell, or
  unset), and a function defined in a command substitution or
  `sh -c` stays there. Text another shell runs (`sh -c '…'`, `flock -c`, `script -c`, `--command=…`, a command
  substitution anywhere, in a `for` list, a `case` word or a `case` pattern too) is read by the same grammar as the
  step, starting from what the step did so far, so everything the step may not do, it may not do there either. A
  database client (`psql`,
  `mysql`, `sqlite3`) is read from a list: its common connection and output options, spelled in full, and SQL with no
  client command (a backslash, a line starting with `.`) and none of the words that run a program, write a file or
  read another file of commands (`COPY`, `PROGRAM`, `system`, `pager`, `tee`, `source`, `OUTFILE`, `edit`,
  `writefile`); any other (`psql -f`, `psql -o`, `sqlite3 -init`, `sqlite3 db '.sh …'`) makes cigen refuse the step.
  A `$NAME` or `${NAME}` in double quotes in the client's words is read with the value an `env:` gives it, so `psql -c "CREATE ROLE $PGUSER LOGIN;"` with `PGUSER: app` in the job's `env:` is read, and the SQL it
  checks is the SQL that runs. The value must be plain text, from the most specific `env:` (the step's over the job's,
  the job's over the workflow's), on a GitHub-only config, in a job whose `container:` sets no `env:`. No earlier step may be an action or name `$GITHUB_ENV` or
  `$BASH_ENV`, which may set variables for later steps. Anywhere but a database client's words, such a variable is
  still a value cigen can't see.
  tar's, rsync's, ssh's, scp's and sftp's options are read from a list too: `tar --to-command`, `--checkpoint-action`,
  `-I`, `rsync -e` with anything but `ssh`, `--rsync-path`, an `ssh -o` setting outside a short list
  (`StrictHostKeyChecking`, `BatchMode`, `Port` and a few more; `ProxyCommand` isn't), ssh's options after the host too,
  `-F`, `scp -S`, `-D` and `sftp -b` make cigen refuse the step, as do `TAR_OPTIONS`, `RSYNC_RSH` and
  `RSYNC_CONNECT_PROG` set to anything, and `PSQLRC` or `PYTHONUSERBASE` naming a path in the project. A build tool
  (`make`, `cmake`, `ninja`, `just`, `task`, `rake`) after any write, a log included, behind a wrapper or by its path
  too (`nice make`, `/usr/bin/make`), makes cigen refuse the step, since a
  committed build file may include what the step wrote, and a written file's name counts anywhere in a later word
  (`make -frules.txt`). `git config` and `git -c` may set only keys that run nothing (`user.name`, `user.email`,
  `safe.directory`, `core.autocrlf`, `core.longpaths` and a few more), never `core.hooksPath`, an alias or a pager, and
  before git's subcommand only `-c`, `--no-pager`, `-P`, `--no-optional-locks`, `--literal-pathspecs` and
  `--no-replace-objects` are read: `--git-dir`, `--work-tree`, `--exec-path`, `--namespace` and any other are refused.
  The same keys are checked in `git clone -c` and `--config`, and a `--template` (clone, init) or `--upload-pack` is
  refused. Only git subcommands that run nothing they're given are read: `difftool`, `filter-branch`, an alias and any
  subcommand not on cigen's list make cigen refuse the step, as do `rebase -x`, `bisect run`, `grep -O`,
  `archive --exec`, `push --receive-pack` and `submodule foreach`. After a command that may install git hooks
  (`pre-commit install`, `husky`, `lefthook install`, `simple-git-hooks`, each also through `npx`, `uvx`, `poetry run`
  and the like, and any `npm`, `pnpm`, `yarn` or `bun` command but an install with `--ignore-scripts`, since a script it
  runs may run husky), any git command, `hub`, or `gh pr checkout`, in that step or a later one, makes cigen refuse the
  step that may have installed the hooks, since nearly every git command runs some hook. So does
  the node module's install, a local action whose steps install, and `pnpm/action-setup` with `run_install`. A script or
  Makefile that installs hooks (`sh tools/setup.sh`, `make setup`) isn't seen, as cigen doesn't read the commands in it
  (#529), nor is a third-party action that commits after an install (`git-auto-commit-action`), nor a tool that runs git
  itself (`semantic-release`, `standard-version`, `git-cz`, `gh repo sync`, `cargo release`), nor `cargo-husky`, which
  installs hooks from a build script during `cargo test`: list the hook files in the job's `inputs` there. A step that
  runs the hooks itself (`pre-commit run`, `prek run`, `lefthook run`, however it's started) hashes the runner's config,
  a `--config` file it names, and the project scripts its hooks run: a pre-commit `repo: local`
  hook's `entry`, lefthook's `run` commands and its `.lefthook/` directory. The files lefthook's `extends:` names count
  too. A lefthook `remotes:` entry fetches another repository's config, so the job always runs unless every remote's
  `ref` is a full commit SHA. A remote pre-commit hook is pinned by the `rev` in its config. `npm version`
  and `yarn version` commit with hooks, so they count as git commands. With npm, pnpm and bun, so does any word starting
  `vers` or `veri`, since npm takes abbreviations. The exception is a command that runs a script (`npm run verify`) or
  only looks a package up (`npm view react version`), with only options cigen knows before it.
  yarn takes no abbreviation, so only `version` itself counts there, and `yarn verify` runs a script. git takes a long option abbreviated, so
  `--templ=` counts as `--template`, `ls-remote --exec` as `--upload-pack`, and each `git config` option is read against
  git's own list with the value it takes (`--comm get` is `--comment get`): one not on it is refused. A
  write while a command sent to the background may still run is refused (add `wait` first) unless it's to a log or
  report. A loop or a function that writes a file is read again with that write known, as its next pass runs after it,
  and a function defined before a write can't be called after it. These forms run nothing, and are read. A backslash in
  double quotes before any character but `"`, `\`, `$`, a backtick or a newline stands for itself,
  as in bash (`printf "a\tb\n"`). A word that may name a file and holds one is hashed both ways: as the name with
  the backslash, the file bash uses (`sh "tools\run.sh"`), and with it read as a separator. A brace group of
  literal alternatives expands to its words
  (`--exclude={"*.br","*.gz"}`), but a word it makes counts as a value cigen can't see wherever it may name a script:
  it's read in a command that runs nothing, as a pattern option's value or among `tar`'s files. A quoted glob is read as
  the value of an option that takes a pattern (`tar --exclude='*.br'`, `rsync --exclude`, `grep --include`,
  `find -name`), and so is a glob among `tar`'s files that starts with a project path (`public/packs*`). The files
  those match (and a directory `tar`, `grep -r` or `rsync` reads, with any `.rsync-filter` in it) are read but not
  hashed: declare them in `inputs` if the result depends on them. A write to a
  system file outside the checkout leaves the commands after it read when the file can't make a program run a project
  file: `/etc/hosts` and `/etc/apt/preferences.d/*` with any content, and `/etc/apt/apt.conf.d/*`,
  `/etc/apt/sources.list.d/*.list`, `/etc/apt/apt-mirrors.txt` and `/etc/docker/daemon.json` when cigen sees all their
  content (`printf` or `echo` of literal words into a redirection, or piped into `tee` or `sudo tee`) and every line of
  it is on an allow-list. A `tee` whose input is redirected (`… | tee f < g`) writes `g`, not the pipe, so cigen sees
  none of it. Any other write outside the project (a copy into those files or their
  directories, `cat f | sudo tee`, content off the allow-list, any other file in `/etc`, `/usr/local/bin` or another
  directory, a dotfile or folder in the home directory, a target built from a variable or a relative path that climbs
  out of the checkout) makes cigen refuse the step, even
  as a step's last command, since a later step may run what it wrote. A download to, or an in-place edit of, a file
  outside the project counts the same way (`curl -o ~/.npmrc URL`, `wget -P /usr/local/bin URL`,
  `gh release download -D ~/.local/bin`, `git clone URL /opt/x`, `sed -i … /etc/…`, `xxd -r`), since what's
  downloaded can change and the runner's copy of an edited file isn't hashed. That covers aria2c, HTTPie, axel and
  copies from cloud storage too (`aria2c -d /usr/local/bin URL`, `http --download -o ~/.npmrc URL`,
  `aws s3 cp s3://b/x ~/.npmrc`, `gsutil cp`, `gcloud storage cp`, `rclone copy`, `azcopy copy`,
  `az storage blob download -f`), with a `file://` destination read as the local path it names.
  A download above the workspace root counts as outside the project:
  `curl -o "$GITHUB_WORKSPACE/../.npmrc" URL`, the same from `${{ github.workspace }}`, a path in the workspace's
  parent (`$RUNNER_WORKSPACE/x`, `${{ runner.workspace }}/x` or `$(dirname "$GITHUB_WORKSPACE")/x`), `$(realpath ..)`
  at the root, and a download into the step's directory after a `cd` above the root (`cd .. && curl -o x URL`). So
  does a download into the step's directory, with `-o`, `>` or `tee`, after a `cd` to the home directory (`cd ~`,
  `cd $HOME` or a bare `cd`) or to an absolute path that isn't a temporary directory (`cd /etc`, `cd /tmp/../etc`), or in a
  `working-directory` or `defaults.run.working-directory` outside the project (`..`, `${{ runner.workspace }}`). A
  `cd` to a variable cigen can't see (`cd "$RUNNER_TOOL_CACHE"`) counts as leaving the project, and so does a later
  `cd` out of a temporary directory (`cd /tmp && cd .. && curl -o x URL`). A
  package runner that fetches a package at whatever version the registry has makes the job always run too: `pnpm dlx`, `pnpx`, `yarn dlx`, `uvx`, `uv tool run` and `pipx run` of a package without
  an exact version (`create-vite@5.5.2`, `ruff==0.6.9` and `ruff@0.6.9` are exact; `@latest`, `^1` and a bare name
  aren't), a `uv run --with` of one, and `npx`, `npm exec`, `npm x`, `bunx` and `bun x` of one that
  isn't exact and isn't installed. Those run the copy in `node_modules` when there is one, so a bare name is read when
  a `package.json` in the step's directory, or one above it, lists it in `dependencies`, `devDependencies` or
  `optionalDependencies`, and the job installed it earlier (`npm ci`, `npm install`, `pnpm install`, `yarn`,
  `bun install` or the node module, in that directory or a workspace root above it). The job then hashes the lockfiles
  of that directory and every one above it. Without the install, `npx` fetches the newest release whatever
  `package.json` says. A range or a tag (`npx eslint@^9`, `npx eslint@latest`) fetches when the installed copy doesn't
  match, so it makes the job always run. A program named apart from its package counts as that package's when a
  lockfile lists it as the package's bin (`package-lock.json`, Yarn 2's `yarn.lock`, `bun.lock`), when it's one of a
  few known ones (`tsc` from `typescript`), or when a declared package is named for it (`@biomejs/biome`,
  `firebase-tools`, `@lhci/cli`) and `pnpm-lock.yaml`, if there is one, says the package has bins. Otherwise name the
  package: `npx -p @commitlint/cli commitlint`. `npx --no` fetches nothing. An exact version's own dependencies still
  resolve when it runs, so a new release of one can change what the job runs. `npx --before=<date>` and
  `uvx --exclude-newer <date>` freeze them, but cigen doesn't count either as a pin yet. Any other program given a
  URL and an output option (`-o`, `-O`,
  `-qO`, `-d`, `--output`, `--out-file`, `--save-to`, `--dir`, `--dest` and the like) or any later word that isn't an
  option (`helm pull URL -d charts`, `npx degit https://github.com/o/r ci`) makes the job always run wherever it
  writes, since cigen can't tell where that is, and so does a subcommand of `aws`, `az`, `gcloud`, `gh`, `pip`, `go` or
  `cargo` cigen doesn't model (`az storage copy -s URL -d ci/x`). That also makes some commands
  that write nothing always run, since a later word may be a destination: `kubectl --server=URL get pods`,
  `lychee URL docs`, `npx wait-on URL tools`. So does a file `touch`, `mkdir`, `rm`,
  `chmod` or `chown` changes at a path built from a value cigen can't see (`touch "$OUT"`, `rm -rf "$(cat list)"`), a
  glob outside the project (`rm -rf ~/.cache/*`), or an assignment before a program that may name where it writes,
  built from such a value (`DESTDIR=$X make install`, `PIP_TARGET=$X pip install x`, `MODEL_DIR="$(…)" bin/rake`): a
  name holding `DIR`, `PATH`, `ROOT`, `PREFIX`, `TARGET`, `DEST`, `HOME`, `BIN` or the like, or a value holding a
  `/`. Each may change something different on each run. cigen sees `$HOME`, `$RUNNER_TEMP`, `$RUNNER_TOOL_CACHE`,
  `$TMPDIR`, `$CARGO_HOME`, `$PWD` and `$(mktemp -d)`, and a variable the step's leading assignments set to such a
  value, before any other command (`T=$RUNNER_TEMP/x; rm -rf "$T"`), when nothing else in the step sets it. Text
  cigen can't see written into `/etc/hosts` or `/etc/apt/preferences.d/` counts too
  (`echo "$ip db.local" | sudo tee -a /etc/hosts`); literal text there leaves the job skipping, and so does the text
  of committed files `cat` names literally (`cat ci/hosts | sudo tee -a /etc/hosts`), unless `cat` also reads its
  input (`-`, `/dev/stdin`, a pipe or a redirection into it), `tee` reads a redirection, a file is one git ignores or
  doesn't have, or the job may have written one of the files earlier, in that step or another: a download
  (`curl -o ci/hosts URL`, `gh run download -D ci`), an action or a module's step (an artifact or a cache restored),
  or any command whose writes cigen doesn't model (`aws s3 sync s3://b/ ci/`, `make`). `cat`'s own `2>/dev/null` or
  `2>&1` changes nothing. Any other writer into those files counts the same way: a download (`curl -o /etc/hosts URL`,
  `wget -O`, `gh release download -O`, `aws s3 cp`), a remote copy (`scp`, `rsync h:…`), a link, a move, an in-place
  edit, or a copy from outside the project (`cp /tmp/h /etc/hosts`) makes cigen refuse the step, while a `cp` or `install`
  of committed project files under the same terms as `cat` (`cp ci/hosts /etc/hosts`) leaves it skipping.
  A literal `touch`, `chmod`, `mkdir`, `rm` or `git config` outside the project does the same on every run, so it
  leaves the job skipping, and so do reads of system files, install prefixes (`./configure --prefix=/usr/local`) and
  build output (`cargo build --target-dir /mnt/target`). In a container job `/__w/_temp`, the runner's temporary
  directory there, is a temporary directory too. Such a path is read with
  `.`, `..` and repeated `/` resolved. A relative target with `..` is read from where the command runs (the step's
  `working-directory` and any `cd` before it), so `cp app ../build/app` from `server/` writes in the project; one in a function is refused, since a function may be called from anywhere. A symbolic link's
  text is read from the directory the link is in, as the system reads it: `ln -s ../build/models data/models` links to
  `build/models`, and `ln -sr` reads its text from where it runs. A link the job makes is a link for the rest of the
  job: a path through it (`ln -s ../.. a/up && echo x >> a/up/../../.bashrc`, in that step or a later one) makes
  cigen refuse the step, since the system follows the link where cigen can't. So does a path through a copy, move or hard link
  of a link (`cp -P`, `cp -a`, `mv`, `git mv`, `rsync -a`, macOS's `ditto`, `ln`), the checkout's or the job's, or
  through a copy of a folder that holds one. An archive may hold links cigen can't see, so a path under where one is
  extracted counts too: `tar x -C x` and `unzip -d x` make `x/…` count. So does any other
  write that may make a link, such as a patch, `git clone` (under its folder), or `git checkout` or `git pull` of
  another tree. One whose folder cigen can't tell, one into the project's root, and one by a program cigen doesn't
  know makes every later path with a folder in it count, in the job's later steps. Writes known to make no link don't
  count: a download, a compressor, `sed -i`, and git commands that write only HEAD's own files (`git restore`,
  `git checkout -- path`, `git submodule update`). A needed job's artifact is the exception too, since the needed
  job's hash covers its files. A path given as an option's value (`--output=x/up/q.log`, `-ox/up/q.log`) counts as
  one given alone. A step under `trust_inputs` that cigen can't read may still copy or make a link: one that runs `ln` or `cp -s`, or `cp`, `mv`, `rsync` or `ditto` while the checkout holds a link or the job
  made one,
  makes a later path under the literal folder its destination starts with count (`plugins/` for
  `ln -s "$dir" "plugins/$name/gems"`). A destination with no literal folder, or a step that changes directory,
  makes every later path with a folder in it count. A destination in the home folder (`~/.local/bin`,
  `"$HOME/.local/bin/"`) is outside the project and makes nothing count. That holds only when the
  whole path is literal, with no `..`, and the folder doesn't hold the project. On CircleCI the project is the job's
  `working_directory` (`~/project`), and on a GitHub-hosted runner it's under `~/work`. On any other runner (self-hosted,
  macOS, Windows or an orb's executor) the project may be anywhere under home, so every home destination counts there.
  The home folder itself (`~`, `"$HOME"`) holds the project on every runner, so a copy into it counts. So may another user's home (`~circleci/project`) or `~+`, so a destination there counts as one with no literal folder. `cp -s` makes a link as `ln -s` does, in any step, and a later
  write to a link the job made (`ln -s /etc/hosts h`, then `echo x > h`) counts as one through it. A destination that names the project by the workspace's path (`~/project/x` on CircleCI,
  `"$GITHUB_WORKSPACE/x"`) counts as the same place in the project. A source under a link or a submodule, or one holding a submodule,
  counts as holding links. Links are matched in any case, as a macOS or Windows disk reads them.
  The exceptions are anything but a dotfile in or under `/tmp` or `$RUNNER_TEMP` (`/tmp/junit.xml`,
  `cp coverage.xml /tmp/artifacts/`, `tar -C /tmp -x`) and a log or
  report (the extensions above) directly in the home directory (`~/test.log`). On CircleCI, a `persist_to_workspace`
  root in the home directory (`mkdir -p ~/ws && echo x > ~/ws/target`) makes cigen refuse the step; a root under `/tmp`
  (`root: /tmp/ws`) lets it skip. A later step of the job that names such a file, or a copy's or extraction's
  source or directory (written
  alone or in an option, `--target-directory=/tmp/d`), other than to read or print it (`sh /tmp/x.log`,
  `apt-get -c /tmp/x.log`, `echo APT_CONFIG=/tmp/x.log >> "$GITHUB_ENV"`), makes cigen refuse the step. That includes a
  write into a directory a copy filled: after `cp coverage.xml /tmp/artifacts/`,
  `pytest --junitxml=/tmp/artifacts/junit.xml` makes cigen refuse the step, so write reports to a directory of their
  own. A path through a symbolic link in the checkout that leads out of it makes cigen refuse the step, and so does an
  extraction that retains its members' absolute or `..` paths (`tar -P`, `--absolute-names`, `unzip -:`), wherever it
  points. So does any extraction by a program whose manual doesn't say it strips both: `cpio -i` (even with
  `--no-absolute-filenames`), `jar x`, `python3 -m tarfile -e`, `pax -r`, `dpkg -x` and `dpkg-deb -x`, `ar xP`,
  `unrar x`, `unar`, `ditto -x`, `unsquashfs`, `cabextract`, `bsdunzip`, `lha x` and `arj x`.
  Their other commands (`cpio -o`, `jar tf`, `ar x`, `lsar`) and `python3 -m zipfile -e`, which strips both, still read.
  Only an option that names a directory counts as where a copy or extraction writes (`-C./build`,
  `--target-directory=/tmp/d`), so `rsync --exclude=/node_modules` and `cp --suffix=/x` don't.
  Running a script from a temporary directory as the command or by a shell or interpreter (`sh /tmp/d/x.sh`,
  `python3 $RUNNER_TEMP/x.py`) makes cigen refuse the step in any step. The one exception is a script under a directory
  of its own in `/tmp` (`path: /tmp/dist`, never `/tmp` itself) that `actions/download-artifact` filled with an artifact
  a job in `needs` uploads, named literally, on a job whose every run is on a GitHub-hosted runner (`ubuntu-*`,
  `windows-*`, `macos-*`, no container): that job's hash is in this one's, so cigen reads `sh /tmp/dist/run.sh`. A
  self-hosted or larger runner, a runner group or an expression may be a machine where an earlier job left files in
  `/tmp`, so there the script is refused. Any
  other action after the download, another download into the same directory, a write there or a path with `..` in it
  makes it refused again. After an `actions/cache` or
  `actions/download-artifact` step restores into a temporary directory (`path: /tmp/d`), so does any later word naming
  a path under it, however it runs (`nohup /tmp/d/x`). A restore anywhere else outside the project counts the same way
  (`~/.cache/d`, `/opt/d`, and `/home/runner/.cache/d` for `~/.cache/d`), each line of a `path:` list and a glob from
  the folder before its first wildcard. A step cigen doesn't model may write anywhere outside
  the project: an action other than `actions/checkout`, `actions/setup-*`, `actions/upload-artifact`,
  `actions/cache` with its save and restore, `actions/download-artifact` and the setup actions cigen's modules use, a
  local action that isn't composite, or a restore whose `path:` holds a variable, an expression or a glob from the
  root. On CircleCI it's `restore_cache` and an orb's command. A call to one of the config's own commands
  (`.cigen/commands/`) isn't one, since cigen reads its steps in turn. After one, a command that names a path outside the
  project makes the job always run, by its program or any word it's given (`sudo /opt/d/x`, `tsx /opt/d/x.ts`,
  `node -r /opt/d/hook.js app.js`, `make -f ~/d/Makefile`). A few utilities that never run their operands are exempt
  (`mkdir`, `cp`, `cat`, `ls` and the like). Programs on `PATH` and in `/usr/bin` or `/bin` still skip, and so do
  scripts in the project. A `path:`
  relative to the workspace counts when it leads into the runner's temporary directory (`../../_temp/d`,
  `${{ github.workspace }}/../../_temp/d`). After a restore into a temporary directory, a word whose `..` climbs above
  its step's directory (`../../_temp/d/x`), or above a variable (`$PWD/../x`), makes cigen refuse the step too, since
  cigen can't tell where it leads. Run scripts
  from the project. A later word naming a folder under a temporary directory that a download or copy filled, or a path
  under it, makes the job always run too: after `curl -o "$RUNNER_TEMP/dl/x.sh" …`, a script may run what's in the
  folder `tools/check.sh "$RUNNER_TEMP/dl"` names. So does the temporary directory itself
  (`"$RUNNER_TEMP"`, `/tmp/`), since a script may walk into the folder from it, a spelling with `//` or `.` parts
  (`//tmp/dl`, `"$RUNNER_TEMP/./dl"`), a short option or an `@` file holding the path (`-I/tmp/dl`,
  `@/tmp/dl/args`), and a local composite action's `run:` step naming it, `${{ runner.temp }}` included. Case is
  ignored and `/private/tmp` is `/tmp`, as on a macOS runner (`/tmp/DL`), and a `..` there counts wherever it leads
  (`/tmp/x/../dl`). Its other folders (`"$RUNNER_TEMP/other"`) don't count. A write into the project counts the
  same way, whatever makes it (a download, a copy, `scp`, `rsync`, `install`, `mv`, `dd of=`, a redirection): after
  `cp src/a.sh dl/a.sh`, a later word ending in that folder (`dl`, `./dl/`, `"$GITHUB_WORKSPACE/dl"`,
  `${{ github.workspace }}/dl`) or a short option holding it (`perl -Idl`, `-Ddl`) makes the job always run, while a
  path under the folder (`dl/y.sh`, a file the project holds) doesn't. A copy counts the folder it copies into, not its
  sources' folders. When cigen can't see what the write put there (a download, a copy from another host or from
  outside the project, `cat /tmp/x.sh > dl/x.sh`, the output of a program that reads the network, a container or another
  git ref, such as `gh api … > dl/x.sh`, `git show origin/main:x.sh > dl/x.sh` or `docker run …` (git reading the commit
  being tested, such as `git rev-parse HEAD > sha.txt` or `git show HEAD:x > f`, doesn't count; any other revision,
  such as `HEAD~1`, `main` or a tag, does, and so does a word before `--` git might read as one, such as
  `git diff src/a.rs`), of a command whose
  words hold a variable or an expression, such as `echo "$SCRIPT" > dl/x.sh`, or of a pipe from any of them), the
  folders above it and the project's root count too: after
  `curl -o tools/dl/x.sh …`, `tools` and `.` (however it's spelled: `./.`, `.//`, `"$GITHUB_WORKSPACE"`) do. A copy
  of a project file, or a command's output written to a file, holds what the hash already covers, so `npx eslint .`
  after `cp .env.example .env` or `cargo test > test.log` still skips. The runner's
  own paths name the roots too (`/home/runner/work/_temp`, `/Users/runner/work/_temp`,
  `/home/runner/work/<repo>/<repo>`). After a cache or an artifact restored into the temporary directory, a read of it
  in any hosted runner's spelling makes the job run every time: `/home/runner/work/_temp`, `/Users/runner/work/_temp`,
  a container job's `/__w/_temp` and Windows' `D:\a\_temp` on any drive. In a local composite action, any expression that mentions the temporary
  directory or the workspace (`${{ format('{0}/dl', runner.temp) }}`, `${{ runner['temp'] }}`) counts as naming
  either, and so does a `with:` value that names a written folder or file, since its `run:` may use it through
  `inputs`.
  In apt's files that's a few settings such as `Acquire::Retries` (never `DPkg::Post-Invoke` or
  `Dir::Bin::*`), and `deb` lines and mirrors with an `http` or `https` URL whose host is a domain name (no `[…]`
  options, `file:`, `localhost` or address). In daemon.json it's `registry-mirrors`, `log-driver`, `log-opts`, `dns` and
  a few more (never `runtimes`).
  A number is read: the processor count (`$(nproc)`, `$(getconf _NPROCESSORS_ONLN)`) and
  arithmetic on it and literal numbers (`$(($(nproc) - 1))`), as the value of an option that takes a count
  (`--jobs $(($(nproc) - 1))`, `make -j$(nproc)`, `--parallel`, `--workers`, and `-n` or `-P` only for `xargs`, `pytest`
  and the parallel_tests commands, since elsewhere they're flags) or in a `$GITHUB_ENV` line. After any other option
  (`python -u $((2+2))`, `make -f $(nproc)`, `sort -n $(nproc)`), after a shell or interpreter, a versioned name
  included (`python3.12`, `pypy3`), or alone (`sh $((1))`) it could name a file, and arithmetic on a variable evaluates
  its value, whose array subscripts can run commands, so these stay refused, as do a typed `$?` and `$#`. One variable
  is a number too: the counter of a `for` loop over literal numbers, inside its body (`sleep $((attempt * 15))` in
  `for attempt in 1 2 3`), unless the body sets it again (`attempt=…`, `read attempt`),
  calls a function the step defined, or the step declares a name reference (`declare -n`). `sleep` takes any
  argument, a variable too, since it reads no file.
  pytest's `-m` and `-k` take an expression, never a path, so a plain variable there is read:
  `pytest -m "not slow$EXTRA"`. The value must be in double quotes, and each `$NAME` or `${NAME}` in it a plain
  variable. `-m` or `-k` must stand alone or be glued to the value (`-m"…"`), never in a cluster (`-vm`), after `--`, or
  after an option that may take it as its value (`-p -m`). pytest runs as `pytest`, `py.test`, `python -m pytest` or
  `uv run pytest`. A `${{ matrix.* }}` there is read only when every value the matrix gives it is a plain word.
  `compgen -G 'tmp/*.json'`, with the glob quoted and inside the project, runs nothing, and the glob becomes an input,
  inside a command substitution too (`[ -n "$(compgen -G 'tools/skip*')" ]`): adding or removing a tracked file it
  matches reruns the job, and `explain` lists it as "listed by `compgen -G`" with the step that lists it. Any other compgen (`-C`, `-F`,
  `-W`, `-V`, a glob from a variable) makes cigen refuse the step.
  Anything outside the allow-list makes cigen refuse the step: a here-doc or a
  here-string (their text isn't read), a carriage return or any whitespace but spaces, tabs and newlines, an arithmetic
  command or expansion (`$[ ]` too) but one on literal numbers and the processor count, a value cigen can't see where it may name a script (below), a command substitution
  holding one, wherever it stands, a template whose value cigen doesn't know (on CircleCI it's pasted in as text, so
  even `echo << pipeline.parameters.x >>` could hold `; cd tools`), an expression in single quotes (GitHub puts it in
  before the shell runs, quotes or not), `~+`, `~-` or `~name`, a move in a pipeline, a command word that expands
  (`$GO tools`, `${{ matrix.cmd }}`, a glob) or a quoted one without a `/` (`"cd"`), any other expression, a backslash escape outside quotes, any other write
  to either file, and the commands that change how later ones run or run other code (`eval`, `source`, `.`, `alias`,
  `trap`, `shopt`, `mapfile`, `readarray`, `exec`, `command`, `builtin`, `kill`, `let`, `fc`, `history`, `enable`). A
  quoted path as the program (`"./tools/x.sh"`, `"${{ github.action_path }}/x.sh"`) is read as the same path unquoted. On
  top of the grammar, a raw-text check for anything that could change directory (`cd` split by quotes, `$'…'`,
  `/dev/stdin`, `env -C`, `make -C`, `git -C`, `pnpm -C`, `docker run -w`) can only refuse a step the grammar would
  place, never place one it refuses. A `$` that ends a single-quoted string (`grep 'version$'`) isn't taken as `$'…'`, unless the step has a comment, a here-doc, a backslash, a backtick or a `$(`, where a quote may start
  somewhere a plain reading misses. A PowerShell or cmd script is placed only when it is one plain command with literal
  words, and single quotes holding `$`, `\` or a backtick, or a backslash in double quotes, are refused there.
  `actions/github-script`'s `script` is JavaScript, so it isn't read as shell. Every name a
  script uses, other than a member (`a.b`) or a key (`{ body: 'hi' }`), must be a keyword, a name the script declares,
  or one of `github`, `context`, `core`, `JSON`, `Math`, `String`, `Number`, `Boolean`, `Array`, `Date`, `console`,
  `Promise`, `Set`, `Map`, `parseInt`, `parseFloat`, `encodeURIComponent`, `decodeURIComponent` and `isNaN`.
  `Object`, `Reflect`, `Proxy`, `Symbol`, `this`, `globalThis` and `fetch` are refused on purpose, and so is a script
  that declares one of Node's globals. A computed member or key must be a digit (`commits[0]`; `payload['head']`,
  `names[i]` and `{ [key]: 1 }` are refused). As a second guard, a script is refused when it holds text such as
  `require`, `import`, `process`, `constructor`, `__`, `fs`, `exec`, `exportVariable` or `addPath` anywhere, comments
  and strings included. An expression outside a string literal is refused too, since its value may add code. A
  `shell:` other than bash or sh with their usual options, or pwsh, powershell or cmd alone, makes cigen refuse the
  step, and so do `BASH_ENV`, `ENV`, `CDPATH`, `HOME`, `OLDPWD` or `PWD` set in an `env:` block or in a script. So does
  a directory cigen can't place: a variable or an expression (`${{ inputs.dir }}`, `cd "$APP_DIR"`,
  `cd "$(dirname "$0")"`, and the workspace followed by one: `${{ github.workspace }}/${{ matrix.package }}`), a glob
  (`cd build-*`), a path that leaves the project (`cd ..` from the root), an absolute, home or temporary path
  (`cd /tmp`, `cd ~`, `cd "$RUNNER_TEMP"`; on CircleCI, any but the checkout's), more than 64 directory changes in one
  step, more than 16 places the script may be in, `pushd -n`, a `popd` or `cd -` with nowhere to go back to, and, on a
  runner cigen can't tell is Windows or not (`runs-on: ${{ matrix.os }}`), a backslash in a path. Write the directory as
  a project path (on GitHub, `${{ github.workspace }}/<path>` too) for cigen to read the step. A `${{ matrix.<key> }}`
  isn't such an expression where cigen knows each value: each instance of a [`matrix:` job](/docs/jobs/#matrix) is read
  with its own values, as it runs (from 0.3.0), so `cd ${{ matrix.dir }}` is followed into each instance's directory,
  `cargo +${{ matrix.toolchain }} test` is a literal argument, and only an instance whose own directory can't be placed
  is refused; a GitHub `strategy.matrix` is read once per value when every value is a plain word or empty. A key that
  only `include:` entries set is read with each entry's value, and empty where a combination may not set it. An expression that
  picks between string literals, `${{ matrix.project == 'webkit' && '--workers=1' || '' }}` (or a chain,
  `a && 'x' || b && 'y' || 'z'`), is read once with each literal when each is a plain word or empty: GitHub puts the
  expression's value in before the shell runs, so its `&&` and `||` never reach the shell, and
  its value is always one of them. Matrix instances and literals share one limit: a step is read at most 64 times in
  all. Only on GitHub: CircleCI's shell sees `${{ }}` as it's written. An expression whose value is always a plain
  token, `github.run_id`, `github.run_number`, `github.run_attempt`, `github.sha`, `github.job`, `github.event_name`,
  `job.check_run_id`, `runner.os` or `runner.arch`, is read as a value cigen can't see, like a variable, and may also
  stand in the file name `cp`, `mv` or `install` writes (`cp tmp/report.json tmp/report-${{ job.check_run_id }}.json`)
  or a redirection writes in the project, since it holds no `/` and is never `..`; no later
  command of the step may run what was written there, since cigen can't match its name. Any other expression still
  makes cigen refuse the step, including some that would be safe: parentheses around a term (`(c && 'a') || 'b'`), a
  literal holding a space or other shell syntax, an empty literal after `&&`, and a conditional in `working-directory:`.
  This errs towards refusing: a step with no change of directory at all is still refused when the grammar can't read it
  (`git commit -m "cd fix"`, an arithmetic expansion).

- A value cigen can't see (a variable, a command's output, a glob, or a `$` or backtick in quoted text another program
  may expand, such as `bash -c 'sh $0' tools/check.sh`) may name the script a command runs, by any route: a shell, an
  interpreter, a wrapper (`timeout`, `nice`, `xargs`), a pipe into a shell (`cat $S | sh`), or a script file another
  program reads (`awk -f $S`). So such a value stands only where it can't name a script: an assignment (`S=$D`), an
  output redirection (`> "$OUT"`), the workspace before a literal path (`"$GITHUB_WORKSPACE/tools/check.sh"`), and the
  arguments of commands that run nothing (`echo`, `printf`, `test`, `[`, `[[`, `true`, `false`, `:`, `exit`, `return`,
  `set`, `rm`, `mkdir`, `touch`, `basename` and `dirname`, `sleep`, `tee` but not for its target
  (only GitHub's own `"$GITHUB_STEP_SUMMARY"` and `"$GITHUB_OUTPUT"`, and a literal path under `$RUNNER_TEMP`), and `cd`, `pushd` and `popd`, whose directory is placed
  or not on its own). The program or pattern of `grep`, `jq` or `tr`, written in single quotes, is that program's own
  text: `jq -r '.[0].name'`, `grep -E '^v[0-9]+'` and `tr '[:upper:]' '[:lower:]'` stand, and
  the files they read are still named and hashed. A double-quoted value (`grep "$P"`) is still one cigen can't see.
  A `jq` command that may load a module is still refused, as described below.
  A few programs whose arguments never name a script take one too, quoted and only as the value of a
  harmless option, written `--opt "$X"` or `--opt="$X"`: `cargo build`, `test`, `check`, `clippy`, `fmt` and `doc` with
  `--target`, `--features`, `-F`, `-p`, `--package`, `-j`, `--jobs`, `--bin`, `--test`, `--example`, `--bench`,
  `--profile`, `--message-format` or `--color` (`cargo build --target "$TARGET"`), `go test` and
  `go build` with `-run`, `-skip`, `-tags`, `-count`, `-timeout` or `-bench` (or the same with two dashes), `curl`
  with `-H` or `-o`, and `docker login -u` with `--password-stdin`; `rustup target add`, `rustup component add`,
  `git ls-files` and `docker push` (or `docker image push`) take a quoted argument too, so `docker push "$IMAGE"` is
  read. So do `xcrun simctl boot`, `bootstatus`, `shutdown`, `erase` and `list`, which take a device and flags:
  `xcrun simctl boot "$DEVICE"` is read (unreleased, on main). Any other `xcrun` tool can run or read a file of the
  repository (`xcrun swift "$f"`), so it stays refused, as do other `simctl` subcommands. Any other docker command is refused with such a value: `docker tag "$IMAGE" app:test`
  would give an image cigen can't see a name a later `docker run` or `FROM` reads. Build output or a download to a
  path built from a value counts too, since it may land somewhere else on each run:
  `go build -o "$OUT/x"`, `cargo build --target-dir "$X"` and `curl -o "$X"` make the job always run. A literal path
  under `$RUNNER_TEMP` is the same place on each run, so `go build -o "$RUNNER_TEMP/x"`,
  `cargo build --target-dir "$RUNNER_TEMP/target"` and `curl -o "$RUNNER_TEMP/x"` are read. An unquoted value splits into
  words, any of which may be an option, so
  `cargo build --target $TARGET` is refused, as are a value standing as an option (`F=--config; cargo build $F …`) or a
  positional argument, `cargo run`, `go run`, and options such as `--manifest-path`, `--config`, `-exec`, `-toolexec`
  and `-ldflags`. Anywhere else cigen refuses the step. Name the script literally, or move the logic into a script file
  the step names. A command substitution's commands are read as the step's own, so a value inside one
  stands where it would stand in the step: `name=$(basename "$(dirname "$dir")")` and
  `MODEL_DIR="$(echo "$dirs" | tr '\n' ',')" bin/rake annotate:clean` are read, `X=$(sh $S)` isn't.
- A step that runs `go` with `-modfile` is refused: cigen sees the file it names, but not the
  `.sum` beside it, which the go command reads too.
- Some commands run what they're handed, so cigen refuses a step that uses them: `sort --compress-program` (and GNU's
  abbreviations, any `sort` option starting `--co`), `find -exec`, `-execdir`, `-ok` and `-okdir` but a delete (below),
  `run-parts`, `parallel`, any `xargs` but `xargs [-0] [-r] [-n N] rustfmt …` and the delete, each also behind a wrapper (`env`, `timeout 9`,
  `nohup`, `stdbuf -oL`), and a function named like a command cigen trusts (`cat() { xargs sh; }`, `xargs() { sh; }`,
  `cargo() { … }`). So does arithmetic on a value cigen can't see (`[[ $S -eq 0 ]]`, `[[ -v $S ]]`, `test -v "$S"`,
  `printf -v "$S"`), which bash evaluates, subscripts and command substitutions included, and an integer variable
  (`declare -i`, `typeset -i`, `local -i`), whose every assignment is arithmetic; a file the step wrote through a
  redirection, `tee` or `dd of=` and then names in a command that may run it
  (`echo "sh tools/$S.sh" > gen.sh; sh gen.sh`); and text a shell runs with `-c` (`bash -c '…'`, `sh -c -- '…'`,
  `bash -c -x '…'`) that holds quotes, a backslash, a glob or braces, which can build a path cigen doesn't see
  (`sh -c "sh tools/run_''me.sh"`).
- Deleting what `find` finds is read: `find … -exec rm -rf -- {} +` (or `-execdir`, `'{}'`,
  `';'`, `\;`), `find … -delete`, and `find … -print0 | xargs -0 rm -rf --` straight after the `find`. Neither `rm` nor
  `find` runs anything it's given, so these can't start a script, the same as a plain `rm`, which was read already. So
  a step that prunes the checkout before an install still lets the job skip:

  ```yaml
  # fragment
  - run: find examples -mindepth 1 -maxdepth 1 -type d ! -name ${{ matrix.example }} -exec rm -rf -- {} +
  ```

  Only one shape is read, whose targets stay inside the directory `find` starts from (relative to where the step is,
  which isn't always the project): plain relative paths without `..`, nothing followed through a symlink (`-L`, `-H`
  and `-follow` are refused), tests that pick by name, path, type or depth (`-name`, `-iname`, `-path`, `-ipath`,
  `-type`, `-mindepth`, `-maxdepth`, `-empty`, `-prune`, `-depth`, with `!`, `-o` and quoted parentheses), and `rm`
  with only its delete options and `{}` as its last word before `+` or `;`. A `find … -delete` keeps to the same shape:
  `find .. -delete` or `find -L . -delete` makes cigen refuse the step. A pattern after `-name`, `-iname`, `-path`
  or `-ipath` may be a quoted glob (`-name '*.pyc'`); an unquoted one is the shell's to expand, so it's refused.
  `xargs` must be `xargs -0 [-r] rm` straight after one plain `find … -print0`: not a `{ }` group or a redirection, and
  a step that defines a function named `find` anywhere is refused. Any other `find -exec` or `xargs rm` still makes cigen refuse the step. A `{}` is text, as bash
  reads it, alone or inside a word (`xargs -I{}`), and so is any group without a comma or `..` (`{name}`).

  The hash is taken before any of the job's steps run, so a delete can't hide a change from it. A delete can still
  widen what a later tool reads: removing `.eslintignore`, `.dockerignore` or a `tsconfig.json` with `exclude` makes
  that tool read files it skipped before. If a step deletes such a file, list what the tool then reads in the job's
  `inputs`.

- What a pipe carries is text cigen doesn't see, and a command may run it (`echo $S | xargs sh`,
  `printf tools/%s.sh check | xargs -n1 sh`, `curl -sSf https://example.com/install.sh | sh`). So after a `|` only a
  command that runs nothing, a filter that runs nothing it reads (`cat`, `grep`, `head`, `tail`, `sort`, `uniq`, `wc`,
  `cut`, `tr`, `jq`), a checksum of what the pipe carries (`cat db/schema.sql | shasum`: `sha256sum` and its kin with no
  argument, or `shasum -a 256`; `-c` reads the files the text names, so it's refused), `xargs rustfmt` (`git ls-files -z '*.rs' | xargs -0 rustfmt --check`), `xargs rm` after a `find`
  (above), or `docker login --password-stdin`, is read, and so is an inline program proven only to filter or print,
  above (`getent hosts db | awk 'NR == 1 { print $1 }'`); a `sed` or `awk` that may run a command
  (`sed e`, `system()`, a pipe in its program) or reads its program from a file isn't. Anything else after a pipe
  makes cigen refuse the step, a `curl … | sh` installer included: a remote script is an input cigen can't hash.
  Download a pinned file, check its checksum and run it, or run a script from the repository, to let the job skip.
- A `jq` program can load a module file (`import "m" as m;`, `include "m";`, `modulemeta`) from a library path, and
  cigen doesn't follow the load. So cigen refuses a `jq` command with a library path (`-L lib`,
  `--library-path`), or with one of those words anywhere in its arguments. It also refuses a program held in a variable
  (`jq "$PROGRAM"`), and a cluster of short options with `f` or `L` in it (`-rf`, `-nL`): write `-r -f`. A program file
  given with `-f` or `--from-file` is read too: it's the first argument that isn't an option or an option's value. If
  it holds one of those words, or isn't a file the job's hash reads, the job always runs. `gojq` and `jaq` are refused
  the same way, along with any `-f` or value cigen can't see in their arguments. Write the module's definitions into
  the program file to let the job skip.
- A value cigen knows is put in before the step is read. A `${{ matrix.<key> }}` whose values are all plain words in the
  job's `strategy.matrix` (its lists, and `include` entries that set a listed key) is read once with each. A cigen
  command's `<< parameters.x >>` is read with its default and with each call's value, whatever the value is: one word,
  several (`extra: ffmpeg libpam-dev`) or none, since cigen puts it in before any shell runs and the result is the
  text that runs. So `sh << parameters.script >>` with a default of `tools/check.sh` follows
  that script, and an argument that holds shell syntax is read as that syntax. A step's `working-directory` (or an
  action's `working_directory` input) that holds a parameter is placed with each value too, and the step is read from
  each. cigen reads the text by calling the
  same function the provider fills it with: one pass from left to right over the text as written, so a value put in
  is never read again for templates, and a value ending in a backslash escapes nothing. On GitHub a `\` before `<<`
  stays and the template after it is filled; on CircleCI, `\<<` is CircleCI's escape and starts no template. On
  CircleCI, a value that builds a tag (`<` before `< parameters.x >>`) makes cigen refuse the step, since nothing shows
  that CircleCI doesn't fill it again. Only an argument that holds a template itself (`<< pipeline.parameters.x >>`)
  is a value cigen can't see, and so, for now,
  are one that forwards a calling command's parameter (`- inner: { x: '<< parameters.y >>' }`), a null (`extra: ~`)
  and one that holds a heredoc's `<<`: where such a value may name a script, cigen refuses the step. At most 64
  combinations are read; past that, and for a matrix value from `fromJSON`, an expression, or a key only `include`
  sets, cigen refuses the step.
- The steps a [module](/docs/modules/) adds aren't read by the grammar: their text is cigen's own, and every parameter
  that reaches it is checked as a plain value (letters, digits and a few punctuation marks) when you generate, so
  `without: ['x; cd ..']` is an error. The module's parameters and the files it names are in the job's hash.
- A program that writes `$GITHUB_ENV` or `$BASH_ENV` itself with no `$` in the step's text (a script the step runs,
  `python -c '…'` reading `os.environ`) isn't seen. What it writes there (a startup file, a directory variable) can move
  later steps.
- A CircleCI template where a value may stand (`echo`, `test`, an assignment) is pasted in as text, so a pipeline value
  holding shell syntax (`; sh tools/x.sh`) can run a script cigen doesn't hash. The value itself is in the hash.
- A `cd` in a script the step runs isn't seen.
- Inline interpreter code that builds a script's path (`python3 -c "import os; os.system('sh tools/' + 'x.sh')"`,
  `node -e`, `perl -e`) isn't seen. Put such logic in a script file the step names. A file one step writes in the
  project (a redirection, `tee`, a download's output, a copy to a named file) and a later step of the job runs, there or
  in a local composite action, makes cigen refuse the step that runs it. So does any later command that may run something after a step
  that writes files cigen can't list: a download named by its URL (`wget URL`, `curl -O`), `git clone`, `checkout` or
  `pull`, an extraction, a directory copy, or a name it can't see (`curl -o "$OUT"`), a download, checkout or install
  whose files its source names (`gh release download`, `gh run download`, `gh repo clone`, `gh repo fork --clone`,
  `gh pr checkout`, `pip download`, `pip install -t`, `aria2c`, `http --download`, `axel`, a copy from cloud storage
  into the project (`aws s3 cp`/`sync`, `gsutil cp`, `gcloud storage cp`, `rclone copy`, `azcopy copy`,
  `az storage blob download`; an upload writes nothing here), `curl -K`, `svn checkout`,
  `svn switch`, `hg clone`, `hg pull`, `cargo vendor`, `cargo install --root`, `go get`, `go mod vendor`,
  `go work vendor`, `apt-get download`, `cmake --install --prefix`, `make install DESTDIR=`; a subcommand counts after
  global options too, `svn --username u checkout`, and a short option in a cluster, `pip install -qt`), or an artifact
  no needed job uploads (below). A build tool after an earlier step wrote a file it reads without
  being told (`make` after a `Makefile`, `go` after a `.go` file, `cargo` after a `.rs` file) is refused too. A file a later step's program reads without naming it isn't seen.
- A cache is taken as given: cigen doesn't check what `actions/cache` restores into the project (`node_modules`,
  `.venv`, `target`), because its key is yours to build from what the job reads, as cigen's own modules build theirs. A
  key that leaves out a file the cached files depend on can restore stale files into a job that skips. An artifact
  `actions/download-artifact` downloads by a `name:` that a job this one needs (directly or through other jobs)
  uploads with `actions/upload-artifact`, with none of `run-id`, `repository`, `github-token` or `pattern`, comes from a
  job whose hash is in this one's. Names are compared as the names they become: each
  `${{ matrix.<key> }}` is put in from each combination GitHub runs the job with (its lists, less `exclude`, with
  `include` as GitHub adds it; a key a combination lacks reads as empty), in the uploading job and in this one, and
  `${{ github.sha }}`, `run_id`, `run_number` and `run_attempt` match only themselves. A name with any other expression
  (`env`, `inputs`, a matrix from an expression) isn't known. Matrix keys match without case (a matrix or an `include`
  or `exclude` entry spelling one key two ways isn't known), and values compare as GitHub's `==` does (strings without
  case, numbers and booleans as numbers). A job this one doesn't need that uploads a name the download may take (in any
  letter case, or a name cigen can't expand) makes it unknown too: a needed job may upload nothing (skipped, or its
  upload skipped by an `if:`), and that job's artifact is then the one downloaded. An upload counts by
  `actions/upload-artifact` (owner and repository in any case, and its sub-actions such as `merge`) and
  `actions/upload-pages-artifact`, by the upload steps of a local composite action (read from the project when the job
  is hashed, `./src/x` under a checkout's `path: src` as the project's `x`), and by any other local action or a
  sub-action whose default name cigen doesn't know, which may upload any name whatever its inputs. Except: from `actions/upload-artifact` v4 on, an artifact is immutable and its name unique in the run,
  so another job's upload that can't replace one (`@v4` or later, by tag or by a release's commit SHA, with no
  `overwrite: true`) doesn't count when the needed job's own upload of the name is certain: v4 or later, with no `if:`
  or `continue-on-error`, and `if-no-files-found: error`. Either that upload made the artifact, or it failed and so did
  its job. A downloading job whose own `if` calls `always()`, `failure()` or `cancelled()` may run after that failure,
  so it counts every upload. cigen lists the release commits up to v7.0.2 (11 Dec 2026). A commit of a later release
  reads as an older release until cigen lists it, and `validate` and `generate` say so
  (`upload_artifact_unlisted_release`); updating cigen, or pinning a tag, fixes it. Another job's name using a key some combination lacks may
  be any name too. A name with no matrix value is that one name in every instance of its job, a cigen `matrix:` job's
  included. A name that holds a command's parameter (`<< parameters.name >>`) may be any name. Another job's name that uses a matrix with `include`, `exclude` or a value that isn't a string (a
  number, a boolean) may be any name, since GitHub compares and spells those by its own rules (a float `1.0` names
  `-1`). A remote action that uploads by itself, or `actions/github-script` calling `@actions/artifact`, isn't seen.
  With no such job, a missing upload only fails the download. When the needed upload's `path:` is one archive
  (`dist/app.tar.gz`), a later `tar` or `unzip`
  from the project's root that reads only that archive where the download put it (`tar xzf app.tar.gz` after
  `path: ./`) stays readable, unless another command named the archive first (`az storage blob download -f
app.tar.gz`). Any other artifact (from another run or repository, by a pattern, with no name, or a name no needed job
  uploads), any other archive, and one a third-party action downloads (`dawidd6/action-download-artifact`) is a write
  cigen can't list.
- A program can still run a script through a variable cigen doesn't list whose value names it without a script's
  extension (`TOOL=tools/check`), or a source file the step writes and then builds. A configuration file one step
  writes and a later step's program reads without naming it isn't seen either (above). A `PATH` directory
  that's a symbolic link into the checkout, and a self-hosted runner's work directory under a name other than `_work`,
  aren't seen.
- A command that runs something in another directory through its own option (`sudo -D`, PowerShell's
  `Start-Process -WorkingDirectory`; only `env -C`, `make -C`, `git -C`, `pnpm -C` and `docker run -w` are handled)
  isn't seen. Declare the files it uses in `inputs`.
- A `cd` through a symbolic link is followed by name. A `..` after a link in the checkout (`cd link && sh ../check.sh`,
  or `working-directory: link` and `sh ../check.sh`) makes cigen refuse the step; a link that appears only after you
  generate makes the job's hash a value used once when it hashes, so it runs. A link the job creates itself isn't
  seen.
- Image tags (`rust:latest`) are resolved to the digest their registry gives when the job is hashed (see
  [moving image tags](/docs/skipping/#moving-image-tags)), the job's own images and
  the image of each container a step starts with `docker run` or `docker create`. So are the images a step's Docker
  build pulls (each `FROM`, `COPY --from` and `RUN --mount` `from=` of its Dockerfile) and a compose file's `image:`
  entries. A private image runs its job every time, unless it's pinned by digest.
- A tag a container runs from isn't resolved when a script the step runs starts that container. A tag there can move
  to a new image with no change to the hash. Pin those images by digest.
- Floating Rust channels and the `node` module's loose Node versions are resolved (see
  [floating toolchains](/docs/skipping/#floating-toolchains)).
- Only the `rust` module's toolchain is resolved. A toolchain a step installs itself (`dtolnay/rust-toolchain@stable`,
  `rustup toolchain install nightly` in a `run:`, `cargo +${{ matrix.rust }}` with GitHub's own matrix) hashes as the
  words in the step, so a new release doesn't rerun the job. Use the module, in a cigen
  [`matrix:`](/docs/jobs/#matrix) for one toolchain per entry.
- Toolchain pins and lockfiles go into every job, so a `yarn.lock` change reruns Rust jobs too, unless the job lists
  its [`toolchains`](#toolchains).

## `toolchains`

By default every job hashes every toolchain's lockfiles and pins, so a
`yarn.lock` change reruns a job that only runs `cargo`. A job that lists its toolchains hashes only theirs, and skips
when another toolchain's lockfile changes.

**You vouch for the list.** cigen doesn't check it: it can't see what a program starts. If a script, hook, alias or
tool the job runs uses a toolchain the list leaves out, the job skips when that toolchain's lockfile changes, and its
pass no longer says the build works. Two ways that happens:

- A package script that runs another toolchain. `toolchains: [node]` on a job whose step is `yarn build`, where
  `package.json` has `"build": "napi build"` and the `napi` CLI runs `cargo`, skips when `Cargo.lock` changes. List
  `rust` too.
- A cargo alias. `toolchains: [rust]` on a job whose step is `cargo assets`, where `.cargo/config.toml` has
  `[alias] assets = "run -p xtask -- assets"` and the `xtask` runs `yarn`, skips when `yarn.lock` changes. List `node`
  too.

The same goes for a toolchain's own build and test commands, which run the project's code: a `build.rs` that runs
`yarn`, specs that compile assets with `yarn`, or a `pip install .` whose build backend runs `cargo`. When in doubt,
leave the key out: the job then hashes every toolchain's files, as before.

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      lint_js:
        image: ubuntu-latest
        inputs: ['app/javascript/**']
        toolchains: [node]
        steps:
          - run: yarn install --immutable
          - run: yarn lint
      assets:
        image: ubuntu-latest
        inputs: ['app/**']
        toolchains: [ruby, node] # bin/rails runs yarn, which cigen can't see
        steps:
          - run: bundle install
          - run: bin/rails assets:precompile
```

### From a template or the workflow

A [template](/docs/jobs/#templates) or a workflow can set `toolchains` for the jobs that don't set their own. A job's own list replaces its templates' list, and a template's replaces the workflow's.
`cigen explain <job>` says where each toolchain came from.

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    toolchains: [rust]
    jobs:
      clippy:
        image: ubuntu-latest
        inputs: ['src/**']
        steps:
          - run: cargo clippy -- -D warnings
      site:
        image: ubuntu-latest
        inputs: ['website/**']
        toolchains: [node] # its own list replaces the workflow's
        steps:
          - run: cd website && pnpm install && pnpm build
```

Nobody wrote an inherited list while looking at the job's steps, so `cigen validate` checks it against them
(`unlisted_toolchain`). When a step of the job, or of a command it calls, runs one of a toolchain's commands or setup
actions by name, and the list leaves that toolchain out, `validate` refuses the job and names the step. Add the
toolchain to the template or the workflow, or give the job its own `toolchains:`. The check reads each step as
written, so a command in a comment counts. A job's own list isn't checked.

A job with a `toolchains` list hashes the root lockfiles and pins of:

- the toolchains in the list: `go`, `java`, `node`, `php`, `python`, `ruby`, `rust` or `terraform`;
- the toolchains of its [modules](/docs/modules/) (`rust`, `node`, `ruby`);
- every toolchain whose command (`yarn`, `bundle`, `cargo`, `python`, …) or setup action (`actions/setup-node`) stands
  as a word anywhere in its steps, in the commands it uses, in the scripts and local actions those name, and in the
  root `package.json` scripts it runs. This is a plain text match, so a word in a comment counts too: it can only add a
  toolchain, never drop one, and it doesn't make up for a short list.

`.tool-versions` and the mise files (`mise.toml`, `.mise.toml`, their `.local` forms and `mise.lock`) can pin any
tool, so a job without the list hashes all of each. A job
with it leaves out the pins of other families' toolchains: a Rust job no longer reruns when
`mise.toml` pins a newer Node, whether it's spelled `node`, `nodejs`, `asdf:mise-plugins/asdf-nodejs` or
`aqua:nodejs/node`, unless its steps run a Node command. Every other pin still counts, since cigen can't tell what runs
it: a package (`npm:prettier`, `cargo:ripgrep`), a tool run under another name (`ripgrep` as `rg`) or by a Makefile or a
pre-commit hook. So does the rest of a mise file (`[env]`, `[tasks]`, `[settings]`), and a mise file that isn't valid
TOML counts whole. A package keeps its runtime's pin: with `npm:prettier` pinned, so is Node's (`pipx:` and `pip:`
keep Python's, `gem:` Ruby's, `cargo:` Rust's, `go:` Go's). A job whose steps name `mise` (`mise run lint`,
`mise install`, `jdx/mise-action`) keeps every pin: mise installs all of them and runs tasks cigen doesn't read. A job
that reaches another family's toolchain where cigen doesn't read (a Makefile that runs `node`, or `mise run` in a
Makefile or a script cigen can't see) should name that family in its list; otherwise a broken Node pin can leave it
skipping. Every `package.json` and `package.json`'s `packageManager` belong to `node`: a job whose list leaves `node`
out doesn't hash them. The list changes only the root files listed under [derived inputs](#derived-inputs): a module
still hashes its own lockfile at its `path`, and what a job `needs` is hashed as before.

The commands and actions that count for each toolchain:

| Toolchain   | Words                                                                                                                                                |
| ----------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `go`        | `go`, `gofmt`, `actions/setup-go`                                                                                                                    |
| `java`      | `java`, `javac`, `gradle`, `gradlew`, `mvn`, `mvnw`, `actions/setup-java`                                                                            |
| `node`      | `node`, `npm`, `npx`, `pnpm`, `pnpx`, `yarn`, `bun`, `bunx`, `corepack`, `actions/setup-node`, `oven-sh/setup-bun`, `pnpm/action-setup`              |
| `php`       | `php`, `composer`                                                                                                                                    |
| `python`    | `python`, `python2`, `python3`, `pip`, `pip3`, `pipenv`, `poetry`, `uv`, `uvx`, `pytest`, `tox`, `nox`, `actions/setup-python`, `astral-sh/setup-uv` |
| `ruby`      | `ruby`, `gem`, `bundle`, `bundler`, `rake`, `rails`, `rspec`, `rubocop`, `ruby/setup-ruby`                                                           |
| `rust`      | `cargo`, `cargo-*`, `rustc`, `rustfmt`, `rustup`, `dtolnay/rust-toolchain`, `Swatinem/rust-cache`, `actions-rust-lang/setup-rust-toolchain`          |
| `terraform` | `terraform`, `terragrunt`, `tofu`, `hashicorp/setup-terraform`                                                                                       |

A tool run by its own name (`eslint .`, `tsc`, `napi`) matches none of these: list its toolchain. A script is followed
one level: the scan reads `tools/a.sh` when a step names it, but not `tools/b.sh` that `a.sh` runs. A package script's
`pre` and `post` hooks are read with it.

### `toolchains: none`

A job that uses no toolchain says `toolchains: none`. It hashes no toolchain's root lockfiles or
pins, so a `Cargo.lock` or `yarn.lock` bump doesn't rerun a job that only checks Markdown or shell scripts. A template
or a workflow can say it too.

`none` fails closed. `cigen validate` refuses it when a step (or a step of a command the job uses, or a module) holds a
word from the table above, naming the toolchain, the word and the pin to list:

```text
job `check-markdown` says `toolchains: none`, but `rustup` in step 0 runs rust: a change to rust's lockfiles and pins
wouldn't rerun the job
  List `/rust-toolchain` or `/rust-toolchain.toml` in the job's `inputs` if the job uses rust's pin but not its
  lockfiles, or list the toolchain (`toolchains: [rust]`).
```

Listing the pin is how a job says it installs a toolchain but builds nothing with it, such as a setup script that runs
`rustup` to install a tool. The job then hashes the pin it lists and none of the toolchain's other files:

```yaml
# fragment
check-markdown:
  toolchains: none
  inputs: ['**/*.md', /rust-toolchain.toml]
  steps:
    - run: ./scripts/prepare.sh --modules=rustup,markdownlint && markdownlint '**/*.md'
```

Only a pin named by its path counts (`/rust-toolchain.toml` or `rust-toolchain.toml`), not a glob that happens to
match it, and not one an `exclude` of the job's `inputs` matches, since then it isn't hashed. A toolchain found only where `cigen validate` doesn't look, such as in a script a step runs or a package
script, is still hashed: `none` drops a toolchain only when the job's steps show it doesn't build with it.

An empty list (`toolchains: []`) is an error that points to `none`, and so are `none` inside a list and a bare word
other than `none`. A toolchain listed twice and one cigen doesn't know are errors too.
Adding, removing or changing the list changes the job's hash, so the job runs once; reordering it doesn't.
[`cigen explain <job>`](/docs/cli/#cigen-explain) lists each toolchain, whether the job hashes it, and why:

```text
Toolchains (root lockfiles and pins added to the hash; a file `inputs` or a step names is hashed anyway):
  node: added, the job's `toolchains`
  ruby: added, `bundle` in a step
  rust: not added, narrowed away: no module, `toolchains` entry or command of the job names it
```

## Trusting a step

> `trust_inputs` and `strict_inputs` replace `vouch:`, which 0.4.0 read and 0.5.0
> refuses as an unknown key.

When cigen can't read all of a step, it can't tell which files the job depends on, so it refuses the step (see
[known gaps](#known-gaps)): a script the strict grammar can't read, a `uses:` of a local action cigen can't place, a
directory it can't place, a variable a step's `env:` sets that changes how a script starts, a Docker build whose
context it can't see. By default (`strict_inputs: true`) a refused step is an error in `cigen generate` and
`cigen validate`, code `refused_step`, located like any other config error:

```yaml
# cigen.yml
# error: cigen can't read all of it
provider: github

workflows:
  ci:
    jobs:
      lint:
        image: ubuntu-latest
        inputs: ['tools/**']
        steps:
          - name: Lint
            run: sh "$LINT_SCRIPT"
```

```text
error: cigen.yml (at workflows.ci.jobs.lint.steps.0): job `lint` (workflow `ci`), step 0 `Lint`: cigen can't
read all of it, so it can't tell what the job depends on: …
```

The error's help says how to rewrite the step so cigen reads it, which is the best fix when you can. Otherwise, give
the step `trust_inputs` (below) if its effects are covered by the job's inputs, set `strict_inputs: false` to set it
aside with a warning, or, for a step whose result can change with nothing in the project changing, set
`always_run: true` on the job.

A few `trust_inputs` per project are expected and normal. cigen doesn't have to work out everything a step does: a
step it can't read, refused with a pointer to the job's `inputs` and `trust_inputs`, is a fine outcome. When several
steps are refused, `cigen validate` ends with how many, in how many jobs, and these two ways out.

### `trust_inputs` on a step

`trust_inputs: "<reason>"` beside a step's `run:` or `uses:` trusts that step. It works like an `unsafe` block in
Rust: cigen skips its checker for that step, and you take responsibility that the step's effects, and anything it
leaves behind for later steps, are covered by the job's inputs and what cigen detects. cigen can't check the reason.
If the step runs or reads a project file the job doesn't hash, the job skips when that file changes, and its pass no
longer says the build works. Trust only a step whose every command you know, and list any project file it reaches
without naming it in the job's `inputs`.

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        inputs: ['app/**', 'spec/**']
        steps:
          - name: Link plugin gems
            run: |
              for dir in /opt/app/plugins/*/gems; do
                ln -s "$dir" "plugins/$(basename "$(dirname "$dir")")/gems"
              done
            trust_inputs: links gems from the image; writes no project file the specs run
          - run: bin/rspec
```

A step cigen could clear only by reading prose as prose needs trust too. In a Python, Ruby, JavaScript or TypeScript
file, a line that names a runner counts as running it, and only a line that starts with `#` or `//` is a comment. So
`make` in a docstring or a `/* */` comment leads the search for `$GITHUB_ENV` writes to the `Makefile`, and if the
`Makefile` leads to one, cigen refuses the step. When the script never runs `make`, say so and list what it reads:

```yaml
# fragment
- run: python3 tools/bootstrap.py
  trust_inputs: bootstrap.py names make only in its docstring; it reads only files under tools/
```

**A step that fetches code or data at its latest version has no honest reason.** A `git clone` of another repository,
a rake task that pulls plugins, a `curl` of a "latest" release: nothing in the job's inputs can cover a change on the
other end, and cigen can't see inside a rake task to refuse it. Such a job should set
[`always_run: true`](/docs/jobs/#always_run), not trust the step.

What holds for a trusted step:

- The reason and the step's whole definition are in the job's hash, so editing either reruns the job.
- Trust never removes an input. Every file the step names is still hashed, looked up from where the step starts. Words
  written from `$PWD` (`"$PWD/tools/setup.sh"`, `${PWD}/…`, `$(pwd)/…`, `` `pwd`/… ``) count from where it runs; each
  word that is a glob of project paths (`tools/*.sh`) hashes the files it matches, and each that names a tracked
  directory (`cp -r tools /opt/tools`, `.`) hashes every file under it. `.` is where the step runs: under its own
  `working-directory`, `pip install -e .` hashes that directory, not the project. A step that may change directory
  (`cd`, `pushd`, `popd`, `eval`, `source` or `.` anywhere in it) hashes `.` from every directory it may be in.
- A step that sources a script (`source env.sh`, `. ./env.sh`) or runs `eval` hashes every file in the project. cigen
  doesn't read that text. It may `cd` elsewhere, export a variable a later command reads, or define a function that
  replaces a command (`docker() { ...; }`), so the step's own words no longer say what it reads. Only a `.` in
  command position sources a script: a `.` given to another command (`docker build -t "app:${TAG}" .`) is an
  argument.
- A step that sources only scripts cigen reads in full reads as if it didn't source them, and each
  script is an input of the job. A file of version pins is the usual case:

  ```sh
  # scripts/versions.sh
  export NODE_VERSION=22.11.0
  export APP_RELEASE="2026.12"
  ```

  cigen reads a script only when every line is blank, a comment, or `export NAME=value` with one assignment. The value
  must be a plain word or a quoted string with no `$`, backtick, `\`, `/`, `~` or glob. It can't start with `-`, be `.` or `..`,
  or name a file or folder in the project. The name can't be one that changes what a command runs or reads: `PATH`, the
  shell's own variables (`CDPATH`, `HOME`, `BASH_ENV`, `IFS`), a variable that names a program (`RUSTC_WRAPPER`), or
  one starting with `LD_`, `DOCKER_`, `BUILDKIT`, `COMPOSE_`, `GIT_` or `BASH`.

  The step must also source each script in a set form. Each `source PATH` or `. PATH` stands alone on its own line,
  before any command but `set` with options. PATH is a project path with a `/` in it, a file the commit holds rather
  than a link. The step has no `eval`, and no earlier step may have written the script: an
  action, a module's step, or a write cigen can't name or of that file's name. Any other way of sourcing a script
  hashes every file as above. This holds for a step cigen reads in full too: one that does nothing else cigen refuses
  needs no `trust_inputs`.

- A script sourced in that form that holds more than literal exports is read where its `source` line stands, as if the
  step had its text there. cigen reads it the same way it reads the step itself: a `cd` in it
  moves the commands after it, a script it runs by path is hashed, and anything cigen refuses in a step is refused
  there. The script is an input too. This needs the step to start in one directory, and the script to hold no
  `return` (which would stop it partway), no `source` or `.` of its own, and no `eval`. The script must also be
  complete on its own. A last line ending in `\`, an open quote, a here-doc, or an `if`, loop, `case`, `{` or `(` it
  doesn't close is refused: bash stops at the end of a sourced file, but text read in place would run on into the
  step. It holds only in a step cigen
  reads in full. A trusted or set-aside step that sources such a script hashes every file, as above.

- On CircleCI, a step whose first command is `source $BASH_ENV` (or `source "$BASH_ENV"`, `. $BASH_ENV`,
  `. "$BASH_ENV"`), alone on its line, reads as if that line weren't there. Bash reads
  `$BASH_ENV` before the step's first command, so sourcing it again there changes nothing. This holds only in a step
  that runs bash (no `shell:`, or one naming bash), in a job whose `circleci:` sets no `shell` or `executor`. Anywhere
  later in the step, the line is read as sourcing a script, since an earlier line may have written to the file. It's
  read that way too after a trusted step, or a step in a job with `strict_inputs: false`, that mentions `$BASH_ENV`:
  such a step may have written a line (`cd sub`) that does something when the file is sourced again.
- [`cigen explain`](/docs/cli/#cigen-explain) gives each of these patterns its reason and names the step that added it,
  as in ``tools/** (a directory named by a step cigen didn't read: step 0 `Copy`; 3 files)``.
- cigen still follows what it can read of the step, before the command it refuses and after it: files it writes by
  name (`curl -o tools/dl.sh …`) and symbolic links it makes (`ln -s tools lnk`) are carried to later steps as from
  any step, so a later step that runs a downloaded script or a path through the link is refused on its own, and the
  trust doesn't cover it. That holds for the refused command itself, when it's the write
  (`curl -o a.sh && curl -o b.sh`: the second comes after a download). A line cigen can't split into commands at all
  (a here-doc, `<<<`, `<(…)`, `|&`) is cut at its `;`, `&&`, `||`, `|` and `&` (outside quotes and `$( )`) and read a piece at a time for them,
  and so is what runs inside its substitutions.
- cigen stops following the rest. It doesn't follow:
  - where it changes directory (`cd`, `pushd`, a `working-directory` cigen can't place): it's taken not to move;
  - settings it changes for later programs: a file such as `/etc/apt/…` or `~/.bashrc`, and `$GITHUB_ENV`,
    `$GITHUB_PATH` or `$BASH_ENV`;
  - files it writes whose names cigen can't see (`curl -o "$OUT"`, a clone, an extraction, a directory copy);
  - git hooks it may install;
  - scripts and programs it uses that cigen can't name (through a variable, an expression, an inline program, `eval`,
    a sourced file or a temporary directory), a local action cigen can't place, and a Docker build context it can't
    see.

  Declare in the job's `inputs` every project file the step then reads or runs. `cigen validate`'s error and
  `cigen explain` give this list too.

- Later steps are checked as usual, as if the trusted step had left none of what cigen doesn't follow behind: they
  need nothing more for it. A trust on a step cigen refuses only for what it leaves (the error says "cigen can't follow
  what it leaves for later steps") is needed as long as a later step would be refused for it.
- It works on any `run:` or `uses:` step cigen refuses, in the job or in a [command](/docs/steps-and-commands/) (put it
  on the command's own step). A `run:` or `uses:` step inside a CircleCI `when:` or `unless:` holds it too, and the trust covers that step alone, not the rest of the `when:`'s steps. A step that calls a command, a
  cache step and a `- modules:` step can't hold it, and neither can `run:`'s own mapping, the `when:` itself or
  anything inside a step (`with:`, `env:`): each is an error (`invalid_value`), as is a misspelt key such as
  `trust_input:` and a reason that's empty or isn't text. The key never reaches the generated workflow.
- On a step cigen reads in full, `trust_inputs` gets a warning (code `trust_inputs_unneeded`): remove it.

### `trust_inputs` on a job

A refusal can come from one of the job's own keys rather than a step: a variable an `env:` sets for the whole job (the
job's `env:`, the `env:` of the job's, the workflow's or the top-level `github:` block, or on CircleCI the job's
`circleci: { environment }`, its first docker image's and its executor's), or a `defaults.run.working-directory` or
`defaults.run.shell` cigen can't read. Trust such a key with a `trust_inputs:` mapping on the job, from the key to a
reason:

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        inputs: ['src/**']
        env:
          HOME: /home/github/
        trust_inputs:
          env.HOME: setup writes only files from the inputs there
        steps:
          - run: make test
```

The keys it takes are `env.<NAME>`, `defaults.run.working-directory` and `defaults.run.shell`. It covers that key
only, never a step. A key cigen doesn't refuse, or one the job doesn't set, gets the `trust_inputs_unneeded` warning;
any other key, and a reason that's empty or isn't text, is an `invalid_value` error. A refusal that neither a step nor
a job key can hold (one in a parallel group, or in a command parameter's default) can only be rewritten or set aside.

### `strict_inputs`

`strict_inputs: false` sets refused steps aside instead: each gets a warning (code `step_set_aside`), and the job hashes
its inputs and what cigen detects, so it can skip, as if the step changed nothing they don't cover. It's the same
promise as `trust_inputs`, given for every refused step at once. Set it at the top of the config, on a workflow
(`workflows.<name>.strict_inputs`, beside `skip`) or on a job; the most specific wins (the job's, then the workflow's,
then the project's), and the default is `true`.

Setting aside is for text cigen can't read. A step cigen reads and knows runs a file it never saw makes the job run
every time even then, and `cigen validate` (`job_never_skips`) and `cigen explain` name the file: one an earlier step
or the same one wrote (`curl -o tools/dl.sh …`, then `sh tools/dl.sh`, or `apt-get -c` on a settings file it wrote), a
build file the job wrote that a build tool reads without being told, as in `shuf a -o Makefile; make`, a
path through a symbolic link the job made (`sh lnk/run.sh`), a script in a temporary directory (`sh /tmp/a.sh`), what
a pipe hands a shell (`curl … | sh`), and a local action whose steps run a file an earlier step wrote. Commit the
script or build file and run it from the project, or trust the step if what it runs is covered by the job's inputs.
So does a download to, or an in-place edit of, a file outside the project (`curl -o ~/.npmrc URL`,
`sed -i … /etc/…`): what it leaves can differ between runs with the same hash.

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      lint:
        image: ubuntu-latest
        inputs: ['tools/**']
        strict_inputs: false
        steps:
          - run: sh "$LINT_SCRIPT"
```

A job that runs every time anyway (it has no `inputs`, sets `always_run: true`, builds cigen itself or calls a
reusable workflow) gets no error for a refused step: it can't skip, and `cigen generate` says why it always runs.

Under `strict_inputs`, a refusal never lets a job skip. One that shows up only when the job is hashed (a symbolic link
added after you generate) makes the job's hash a value used once, so the job runs.

### A step blamed for what it left behind

Steps are read in the order they run, a command's steps where the job calls it, so a command the job uses last is read
last. That holds inside a CircleCI `when:` or `unless:` too. A command named elsewhere than as a
step (in a parameter's value) is read both before and after every step. When a step is refused only because an earlier one left something cigen can't
follow, the refusal is blamed on that earlier step, where `trust_inputs` goes: a write to a file cigen can't name
(`cp a.json a-${{ job.check_run_id }}.json`), a script that writes `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV`, or git
hooks it may have installed. The error quotes the write cigen couldn't name and names the later step.

`cigen validate` and `cigen generate` give each error and warning above. `cigen generate` also prints a note for each
job that runs every time by design, with its reason
(`` note: job `test` runs every time: it has no `inputs` ``), so no job runs every time without saying why.
[`cigen explain <job>`](/docs/cli/#cigen-explain) lists the job's trusted, set-aside and refused steps, and
[`cigen replay`](/docs/cli/#cigen-replay) counts the trusted and set-aside ones in its summary.

## Unclaimed files

[`cigen unclaimed`](/docs/cli/#cigen-unclaimed) lists the tracked files no job's hash reads, so you can spot an input a
job is missing before it skips on a stale pass. Some files are meant to be unclaimed: a README, docs no job builds, the
generated CI config. List them under the top-level `unclaimed`, as globs matched like `inputs`, and the command leaves
them out. A file a job reads stays claimed whatever `unclaimed` says, and `unclaimed` changes no hash.

```yaml
# cigen.yml
provider: github

unclaimed:
  - README.md
  - docs/
  - .github/

workflows:
  ci:
    jobs:
      test:
        inputs: ['src/**']
        steps:
          - run: make test
```

An entry must be a glob: an empty one, an input group (`@name`) or a Windows path (`docs\guide`) is an error.

## Letter case

Globs are case-sensitive on every runner, as git is, so every runner hashes the same files. Windows and macOS open
`README.MD` when git has `README.md`, so an input spelled in another case would match nothing while the build reads the
file, and the job would skip when the file changes.
A glob that matches no files, but matches some in another case that none of the job's other inputs hash, is an error
that names git's spelling, when the config loads and when the job hashes; a submodule named in another case counts as a
file:

```text
`README.MD` matches no files, but ignoring case it matches `README.md`: inputs are case-sensitive, on Windows and macOS
too, so spell it as git does
```

Fix it by writing the input as git has it (`README.md`), or by renaming the file in git to match the input.
`['readme.md', 'README.md']` is fine: the second hashes what the first misses. An input group no job uses is checked on
its own. `cigen generate` warns about files that differ only in case where an input matches one (a Windows or macOS
checkout keeps only one of them; `inputs_differ_only_in_case`), and about an input that matches some files only
ignoring case, such as `Split/**` with `split/two.rs`, which a Windows or macOS build reads as one directory
(`input_matches_more_ignoring_case`).

A glob too big for cigen to check its case is an error too, since it can't be hashed safely: a
glob over globset's size limit even on its own, such as a long run of `**` and classes. Split it into
smaller globs. The error quotes the glob's first 80 characters and its length.

Case is compared in ASCII only, as git's case-insensitive matching does: `É.md` and `é.md` count as different names, so
an input in the wrong case of a non-ASCII name isn't caught. Outside a git checkout hashing reads every file on disk, so
the error does too, ignored ones included; the warnings leave out what the project's `.gitignore`
files ignore, such as `node_modules/`.

## See a job's hash

`cigen hash --job <id>` prints the hash CI computes for a job. See [CLI](/docs/cli/#cigen-hash).
