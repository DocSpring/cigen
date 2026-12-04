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
  `require('./.github/wait-for-checks.js')`, a file in an action's `with:`. A local action (`uses: ./path`) brings every
  file in its directory.
- **Toolchain pins and settings** in the project root: `rust-toolchain.toml`, `rust-toolchain`, `.ruby-version`,
  `.node-version`, `.nvmrc`, `.npmrc`, `.yarnrc.yml`, `.python-version`, `.go-version`, `go.mod`, `go.work`,
  `.java-version`, `gradle/wrapper/gradle-wrapper.properties`, `.mvn/wrapper/maven-wrapper.properties`,
  `.terraform-version`, and `package.json`'s `packageManager`.
- **Shared pins**, which can pin any tool: `.tool-versions`, `mise.toml`, `.mise.toml`, `mise.local.toml`,
  `.mise.local.toml`, `mise/config.toml`, `.mise/config.toml`, `.config/mise.toml` and `.config/mise/config.toml`.
- **Lockfiles** in the project root: `Cargo.lock`, `Gemfile.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`,
  `bun.lock`, `bun.lockb`, `poetry.lock`, `uv.lock`, `Pipfile.lock`, `composer.lock`, `go.sum`, `go.work.sum`,
  `.terraform.lock.hcl`.
- **Every `package.json`** in the project, tracked by git. `npm run test` runs whatever the `test` script says, and
  cigen can't tell which job runs a package manager, or in which package.

Every job gets every toolchain's pins and lockfiles, unless it sets [`narrow_inputs`](#narrow_inputs).

A command or service the job doesn't use isn't in its hash, so changing it doesn't rerun the job.

### Known gaps

- Files that a named script mentions aren't followed.
- Paths in steps are looked up from the project root, so a step with a different working directory can miss its script.
- A moving image tag such as `rust:latest` isn't resolved to a digest, so a new image under the same tag doesn't rerun
  the job.
- Toolchain pins and lockfiles go into every job, so a `yarn.lock` change reruns Rust jobs too, unless the job sets
  `narrow_inputs: true`.

## `narrow_inputs`

By default a job's hash covers every toolchain's pins and lockfiles, so a `yarn.lock` change reruns a job that only runs
`cargo`. That's safe, and wasteful. `narrow_inputs: true` gives a job only the toolchains it uses:

```yaml
# cigen.yml
provider: github
narrow_inputs: true

workflows:
  ci:
    jobs:
      test:
        inputs: ['src/**']
        steps:
          - run: cargo test
      lint:
        inputs: ['src/**']
        narrow_inputs: false
        steps:
          - run: make lint
```

Set it at the top level for every job, or on a job, where the job's value wins. A narrowed job gets:

- the toolchains of the [modules](/docs/modules/) it uses, and those listed in its `toolchains`;
- the toolchains whose commands it visibly runs: `cargo test` brings Rust's files, `bundle exec rake` brings Ruby's;
- every toolchain, as soon as it runs anything cigen can't see into.

The shared pins can pin any tool, so they go into every job either way. A narrowed job gets the project's `package.json`
files only with Node.

cigen reads the job's run steps, the commands it uses and its local composite actions. It follows the shell scripts
they run or source (`sh scripts/check.sh`, `. ./env.sh`) in the directory they run in (`working-directory`, GitHub's
`defaults.run`, a literal `cd`). When the job runs npm, pnpm or Yarn, it reads the scripts of every `package.json` in the
project. Every file it read goes into the job's hash, so changing a script that decided the job's toolchains reruns it.

A toolchain's pins and lockfiles count where its commands run, and in the directories above, as well as in the root:
`cd web && pnpm install` brings `web/pnpm-lock.yaml` and `web/.nvmrc`, and the shared pins there. cigen follows the
options that move a tool to another directory: `yarn --cwd web`, `pnpm -C web`, `terraform -chdir=infra`,
`cargo --manifest-path sub/Cargo.toml`, `go -C dir`.

cigen trusts a toolchain's own commands to use only that toolchain: `cargo test`, `rake` and `pnpm build` bring their
own toolchain's files, and nothing else. Commands that run another command are read for the command they run:
`bundle exec`, `gem exec`, `npx`, `pnpm exec`, `yarn dlx`, `npm exec`, `rustup run stable`, `uv run`, `poetry run`,
`find -exec`, a word pnpm, Yarn or Bun runs that isn't their own subcommand or a package script (`pnpm make`), and a
prefix such as `timeout` or `sudo`. A subcommand that runs the project's own code, such as `cargo run`, `cargo xtask`,
`cargo make` (or `cargo-make`) or `go generate`, counts as something cigen can't see into.

Anything cigen can't see into gives the job every toolchain:

- an unknown command (`make`, a binary on `PATH`), an alias (`git my-alias`, a cargo alias, `alias x=make`), or an
  action cigen doesn't know;
- `sh -c` (`bash -lc` too), a shell reading its input, `trap`, a command from a variable, and commands hidden in
  arguments: `git rebase --exec`, `git submodule foreach`, `git bisect run`, awk's `system`, sed's `e`, `${X:-$(cmd)}`,
  `<(cmd)`, `sort --compress-program`;
- settings that name a command: `git config core.hooksPath`, `GIT_EXTERNAL_DIFF=… git diff`, `export GIT_SSH_COMMAND=…`;
- a `<<` that isn't a heredoc cigen can read (a CircleCI `<< parameter >>`, quoted or not), or a heredoc that never
  ends;
- a `cd` it can't follow, when a script or a toolchain's command runs after it: a variable, a directory outside the
  project, a `cd` in a subshell, a pipeline or a function, or one that might not happen (inside `if`, a loop or `case`,
  after `||`, or after `&&` once the list ends);
- a runner that picks packages itself (`pnpm --filter web exec`, `npm exec --workspace`), and `find -execdir`;
- a step whose `shell:` isn't a POSIX shell, a Windows runner (its steps run in PowerShell), or a runner chosen by an
  expression (`runs-on: ${{ matrix.os }}`), which could be Windows.

That's the trade-off: narrowing saves reruns for jobs whose commands cigen can read, and changes nothing for the rest. A
wrong guess would make a job skip when its toolchain changed, so every unclear case includes more.

### What narrowing takes on trust

cigen can't read inside a toolchain's own programs, so it trusts them not to start another toolchain. Projects where
they do:

- `pip install .` or `uv sync` building a Rust extension (PyO3, maturin) with `cargo`;
- `rails assets:precompile` running `yarn` or `npm`;
- `node build.js` calling `cargo` to build a native addon (napi-rs);
- Gradle or Maven frontend plugins running `npm`;
- a runner in `.cargo/config.toml` that runs tests through another tool.

Name the other toolchain in the job's `toolchains`, and a narrowed job gets its pins and lockfiles too:

```yaml
# cigen.yml
provider: github
narrow_inputs: true

workflows:
  ci:
    jobs:
      assets:
        toolchains: [node]
        inputs: ['app/**']
        steps:
          - run: bundle exec rails assets:precompile
```

The toolchains are `go`, `java`, `node`, `php`, `python`, `ruby`, `rust` and `terraform`. Or set `narrow_inputs: false`
on the job.

## See a job's hash

`cigen hash --job <id>` prints the hash CI computes for a job. See [CLI](/docs/cli/#cigen-hash).
