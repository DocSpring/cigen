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
rules apply to the files on disk.

| Glob                | Matches                                                                           |
| ------------------- | --------------------------------------------------------------------------------- |
| `*.md`              | Markdown files at the root only: `*` and `?` stay within one directory.           |
| `**/*.md`           | Markdown files everywhere, including the root: `**/` is zero or more directories. |
| `docs/**/*.md`      | Markdown files in `docs/` and every directory under it, including `docs/a.md`.    |
| `docs/*.md`         | Markdown files directly in `docs/`.                                               |
| `docs` or `docs/**` | Every file under `docs/`.                                                         |

To cover a kind of file everywhere, write `**/*.md`, not `*.md`.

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
- **Commands** the job uses, and the commands those use.
- **Services** the job names.
- **Top-level provider blocks** (`github:`, `circleci:`), which shape every generated job.
- **Files its steps name.** Any word in a step that is a path to a project file: `sh scripts/check.sh`,
  `require('./.github/wait-for-checks.js')`, a file in an action's `with:`. A local action (`uses: ./path`) brings every
  file in its directory.
- **Toolchain pins** in the project root: `rust-toolchain.toml`, `rust-toolchain`, `.ruby-version`, `.node-version`,
  `.nvmrc`, `.python-version`, `.go-version`, `.java-version`, `.terraform-version`, `.tool-versions`, `mise.toml`,
  `.mise.toml`, and `package.json`'s `packageManager`.
- **Lockfiles** in the project root: `Cargo.lock`, `Gemfile.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`,
  `bun.lock`, `bun.lockb`, `poetry.lock`, `uv.lock`, `Pipfile.lock`, `composer.lock`, `go.sum`.

A command or service the job doesn't use isn't in its hash, so changing it doesn't rerun the job.

### Known gaps

- Files that a named script mentions aren't followed.
- Paths in steps are looked up from the project root, so a step with a different working directory can miss its script.
- A moving image tag such as `rust:latest` isn't resolved to a digest, so a new image under the same tag doesn't rerun
  the job.
- Toolchain pins and lockfiles go into every job, so a `yarn.lock` change reruns Rust jobs too. Modules will narrow this
  per toolchain.

## See a job's hash

`cigen hash --job <id>` prints the hash CI computes for a job. See [CLI](/docs/cli/#cigen-hash).
