---
title: Inputs
description: What a job's hash covers. Declared inputs, input groups, and the inputs cigen derives for itself.
---

A job's `inputs` say what its result depends on. When nothing in a job's hash has changed since it last passed, the job
skips. A job without `inputs` always runs.

## `inputs`

A glob, or a list of globs and `@group` references:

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

Globs are relative to the project root, the directory that holds `cigen.yml` or `.cigen/`. In a git repository they match
the files git tracks (`git ls-files`), so build output and untracked files never change a hash. Outside one, the same
rules apply to the files on disk. A checkout owned by another user, as in a container job, works too. If git fails for
any other reason, `cigen hash` stops with git's message rather than guess at the files.

A symlink counts as a file, as in git, and the hash covers both where it points and what it points at: re-pointing it,
changing the file it points at, or adding a file under a directory it points at reruns the job, even when the target is
outside the job's inputs, and outside the project when the project is a directory inside a larger repository. A link
that leaves the repository, or points at nothing, counts by where it points. A link to a file git doesn't track (an
ignored file, say) reads it from disk, which errs towards rerunning; a link to a directory counts the files git tracks
under it.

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

A file name with no `/` matches that name in every directory: `Cargo.lock` includes `tools/Cargo.lock`. Write
`/Cargo.lock` for the root one only.

Separate directories with `/`, on Windows too. In a glob `\` escapes the next character (`docs/\[x\].md` is the file
`docs/[x].md`), so `docs\guide` would match nothing and the job would skip whatever changed there. cigen refuses a `\`
that doesn't escape a glob character, a `\\`, and any glob with a `\` that matches no files, and suggests the `/`
spelling.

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
  `require('./.github/wait-for-checks.js')`, a file in an action's `with:`. A word is looked up from the project root and
  from each directory the step may start in: its `working-directory` (a CircleCI run step's `working_directory`),
  GitHub's `defaults.run.working-directory` (the job's, the workflow's or the top-level `github:` block's), and any
  directory a `cd` or `pushd` in the step moves to, so `cd tools && sh check.sh` names `tools/check.sh`. cigen follows
  the script as the shell runs it: each `cd` from wherever earlier ones went (`cd tools && cd sub` reaches
  `tools/sub`), including directories the script creates (`mkdir -p build && cd build && sh ../configure`), with quotes
  read as the shell reads them (`cd "a b"` is one directory). A command after `&&` or `||` runs only where the one
  before succeeded or failed, each branch of an `if` starts where its condition went, and a `cd` that may not run
  leaves the script in either place (`test -d app && cd app; sh x.sh` looks for `x.sh` in `app` and at the top). A
  failing command stops the script under errexit (GitHub's default `bash -e` and `sh -e`, CircleCI's
  `bash -eo pipefail`), and not without it (`shell: bash {0}`, `set +e`, PowerShell, cmd). A subshell, `popd` and
  `cd -` put the script back where it was. Under PowerShell or cmd (a step's `shell`, `defaults.run.shell`, or a
  Windows runner), a backslash separates paths
  (`cd tools\sub`). The workspace is the project root however it's written: GitHub's
  `${{ github.workspace }}` or `$GITHUB_WORKSPACE` (quoted or not), or the CircleCI job's `working_directory`
  (`~/project` by default) as `~/`, `$HOME/` or `/home/circleci/`. A local action
  (`uses: ./path`) brings every file in its directory.
- **Toolchain pins** in the project root: `rust-toolchain.toml`, `rust-toolchain`, `.ruby-version`, `.node-version`,
  `.nvmrc`, `.python-version`, `.go-version`, `.java-version`, `.terraform-version`, `.tool-versions`, `mise.toml`,
  `.mise.toml`, and `package.json`'s `packageManager`.
- **Lockfiles** in the project root: `Cargo.lock`, `Gemfile.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`,
  `bun.lock`, `bun.lockb`, `poetry.lock`, `uv.lock`, `Pipfile.lock`, `composer.lock`, `go.sum`.
- **Every `package.json`** in the project, tracked by git. `npm run test` runs whatever the `test` script says, and
  cigen can't tell which job runs a package manager, or in which package.

A command or service the job doesn't use isn't in its hash, so changing it doesn't rerun the job.

### Known gaps

- Files that a named script mentions aren't followed.
- A job with a working directory or `cd` target cigen can't place always runs, and `cigen generate` warns about it: a
  script there could be any file. That's a variable or an expression (`${{ matrix.dir }}`, `cd "$APP_DIR"`,
  `cd "$(dirname "$0")"`, and the workspace followed by one: `${{ github.workspace }}/${{ matrix.package }}`), a glob
  (`cd build-*`), a path that leaves the project (`cd ..` from the root), an absolute, home or temporary path
  (`cd /tmp`, `cd ~`, `cd "$RUNNER_TEMP"`; on CircleCI, any but the checkout's), and more than 64 directory changes in
  one step, or more than 16 places the script may be in. So does a change of directory anywhere cigen doesn't model
  exactly: it follows only plain sequences, `&&` and `||` lists, `if`, subshells, `pushd` and `popd`. A `cd` in a
  loop, a `case` branch or a `{ }` group, in a pipeline or a list sent to the background (`cd a && make &`), inside a
  quoted script, `eval` or a substitution (`bash -c 'cd a && make'`, `eval "cd a"`, `x=$(cd a && pwd)`), in an alias,
  or in a here-doc's body makes the job always run, as does any change of directory after a function definition (the
  function may run it), a quote or substitution that never closes, a here-doc that never ends, `CDPATH`, sourcing a project script (`. ./tools/enter.sh`), `env -C`,
  `make -C`, `git -C`, `pnpm -C`, `docker run -w`, `pushd -n`, a `popd` or `cd -` with nowhere to go back to,
  PowerShell's `Set-Location`, and, on a runner cigen can't tell is Windows or not (`runs-on: ${{ matrix.os }}`), a
  backslash in a path. Write the directory as a project path (on GitHub, `${{ github.workspace }}/<path>` too) to let
  the job skip. This errs towards running: the word `cd` anywhere in a command's arguments
  (`git commit -m "cd fix"`), in a here-doc, or after cmd's `&` makes the job always run too.
- A `cd` in a script the step runs isn't seen.
- A command that runs something in another directory through its own option (`find -execdir`, `sudo -D`,
  PowerShell's `Start-Process -WorkingDirectory`; only `env -C`, `make -C`, `git -C`, `pnpm -C` and `docker run -w`
  are handled) isn't seen. Declare the files it uses in `inputs`.
- A `cd` through a symbolic link is followed by name, so `cd link && sh ../check.sh` is looked up beside the link, not
  beside the directory it points to.
- A moving image tag such as `rust:latest` isn't resolved to a digest, so a new image under the same tag doesn't rerun
  the job.
- Floating Rust channels and the `node` module's loose Node versions are resolved (see
  [floating toolchains](/docs/skipping/#floating-toolchains)), but on GitHub `actions/setup-node` installs the newest
  release in its own manifest, which can lag nodejs.org by hours. A job that runs in that window passes on the older
  Node and then skips on the newer one. Pin an exact Node version (`22.12.0`) where that matters.
- Only the `rust` module's toolchain is resolved. A toolchain a step installs itself (`dtolnay/rust-toolchain@stable`,
  `rustup toolchain install nightly` in a `run:`, `cargo +${{ matrix.rust }}` with GitHub's own matrix) hashes as the
  words in the step, so a new release doesn't rerun the job. Use the module, in a cigen
  [`matrix:`](/docs/jobs/#matrix) for one toolchain per entry.
- Toolchain pins and lockfiles go into every job, so a `yarn.lock` change reruns Rust jobs too. Modules will narrow this
  per toolchain.

## See a job's hash

`cigen hash --job <id>` prints the hash CI computes for a job. See [CLI](/docs/cli/#cigen-hash).
