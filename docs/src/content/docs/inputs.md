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

A git submodule under an input glob counts by the commit it's pinned to, as git tracks it: pinning another commit
reruns the job, and nothing inside the submodule counts, so editing its files without committing a new pin doesn't. It
hashes the same whether the submodule is checked out, left empty, or gone. A glob that reaches inside a submodule
(`vendor/lib/**/*.c`, `vendor/lib/src/a.c`, `**/*.c`) counts the submodule's pin in the same way, since git lists
nothing inside it. So does a link to a directory that holds one, or to a path inside one. `.gitmodules` counts only
when it's an input. A link whose path goes into a submodule and out again (`e2e/assets/src/../../t.ts`) counts the file
it ends at and the submodule's pin. `cigen explain` lists each submodule an input counts as `submodule <path> at <pin>`.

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
  `require('./.github/wait-for-checks.js')`, a file in an action's `with:`. A path inside a submodule
  (`sh tools/check.sh`, with `tools` a submodule) counts the submodule's pin, whether it's checked out or not, and so
  does a local action that is a submodule (`uses: ./tools`) or sits inside one.
- **Actions from the repository.** A local action, `uses: ./path` (from the workspace) or `uses: $/path` (the workflow's
  own repository at the running commit), both resolved from the repository's root, brings every file in its directory,
  symbolic links included (hashed by where they point and what they reach, a file or a whole directory), and what its
  `action.yml` names in turn: the local actions its steps use and the files they name. A directory with a `Dockerfile`
  and no `action.yml` is hashed whole. These make the job run every time, with a warning: a directory that isn't in the
  project, a path that leaves it, `$/` with a ref, a link that leads out of the repository or is dangling, a JavaScript
  or Docker action whose `main`, `pre`, `post` or Dockerfile `image` lies outside its directory, a form cigen doesn't
  know, any use of the action path but a literal file under it, and a file in the action that computes a path. Every
  mention of the action path, in its `action.yml` or any text file in its directory, must be `${{ github.action_path }}`
  (in any case), `$GITHUB_ACTION_PATH` or `${GITHUB_ACTION_PATH}` at the start of a word (or just inside a quote),
  followed by `/` and a literal relative path that ends the word and names a file in the action
  (`sh "${{ github.action_path }}/scripts/run.sh"`), never a directory, and a shell must run that file: as the command
  itself with a `sh` or `bash` shebang, or after `sh`, `bash`, `source` or `.`. After anything else
  (`python3 "$GITHUB_ACTION_PATH/main.sh"`, `cat`) cigen can't tell how it's read, and the job always runs.
  Nothing in the `action.yml` of an action that
  names its action path may be a `..` path, `dirname`, `realpath`, `readlink`, a `${NAME%…}` or `${NAME#…}` expansion or
  an `inputs.` reference. A local action hashes only when it's YAML and POSIX shell: every file besides its
  `action.yml` must be a shell script (`.sh`, or no extension and a `sh` or `bash` shebang) or a `Dockerfile`, in
  UTF-8, with none of those, nor `$0` in any form (`${0%/*}`), `BASH_SOURCE`, `BASH_ARGV0`, `caller`, `declare -F`,
  `/proc/`, `ps`, `__dirname`, `__filename` or `import.meta`. Any other file (Python, JavaScript, Ruby, PowerShell, a
  binary, a README, text that isn't UTF-8) makes the job always run, since it may find its own place in ways cigen
  can't check. Only a composite or Docker action hashes, so every JavaScript action always runs, and a Docker action's
  `entrypoint` must be `sh` or `bash`, or left to the image. There's no setting to vouch for any other action: keep its
  logic in shell, or use a remote action, which is hashed by its commit. Some routes still skip when a file they reach
  changed: a step's `shell:` other than bash or sh (`python {0}`); a backslash-continued line, a backtick, or a `(` or
  `{` inside a word before the action path; a path to the action's files from the workspace
  (`python3 .github/actions/x/main.sh`) or a `working-directory:` into the action; a `sh` or `bash` that isn't the
  system's (the action's own `bin/sh`, a `PATH=` before it), and aliases or functions named `sh`, `bash` or
  `source`. A shell script can also find its own place in ways no list of words covers. A Docker action's image is
  hashed by its name: a Dockerfile `FROM` without a digest, or `image: docker://alpine:3`, can change with no change to
  the hash; pin a digest. A literal starting with `/` (`$GITHUB_ACTION_PATH//etc/hostname`) isn't in the action.
  Anything else
  makes the job run: the path on its own (`cd "$GITHUB_ACTION_PATH"`, a `working-directory`, an assignment, a write to
  `$GITHUB_ENV` or `$GITHUB_OUTPUT`), a directory under it (`cd "$GITHUB_ACTION_PATH/sub"`), another spelling
  (`github['action_path']`, one inside a longer expression), or anything more in the same word. A `uses:` counts only as
  a step's own key, not inside `with:` or `env:`. Paths a step computes at run time without naming the action path (from
  a variable, an input or a command's output), and absolute workspace paths (`$GITHUB_WORKSPACE/...`, or
  `/github/workspace` in a Docker action), aren't followed: the job is hashed without what they reach. An action from
  another repository (`owner/repo@ref`) is hashed by the commit its tag or branch points to, and a step's
  `uses: docker://image:tag` by the digest its tag points to, so a ref or tag that moves to new code reruns the job
  (see [actions by tag or branch](/docs/skipping/#actions-by-tag-or-branch)). The actions a remote composite action
  uses in turn, and the image a local Docker action names (a Dockerfile `FROM`, or `image: docker://` in its
  `action.yml`), are hashed by name only: one that moves to new code doesn't rerun the job.
- **Toolchain pins** in the project root: `rust-toolchain.toml`, `rust-toolchain`, `.ruby-version`, `.node-version`,
  `.nvmrc`, `.python-version`, `.go-version`, `.java-version`, `.terraform-version`, `.tool-versions`, `mise.toml`,
  `.mise.toml`, and `package.json`'s `packageManager`.
- **Lockfiles** in the project root: `Cargo.lock`, `Gemfile.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`,
  `bun.lock`, `bun.lockb`, `poetry.lock`, `uv.lock`, `Pipfile.lock`, `composer.lock`, `go.sum`.
- **Every `package.json`** in the project, tracked by git. `npm run test` runs whatever the `test` script says, and
  cigen can't tell which job runs a package manager, or in which package.

A command or service the job doesn't use isn't in its hash, so changing it doesn't rerun the job.

The patterns cigen adds (every `package.json`, a module's inputs and lockfiles) count a submodule only when they reach it
by name. A pattern counts a submodule it matches, or one its leading path segments before any glob go inside:
`node: { path: web }` with `web` a submodule counts `web`'s pin through `web/pnpm-lock.yaml`. `**/package.json` doesn't
reach inside any submodule, so a new pin doesn't rerun every job. A module whose path is inside a submodule reads its
lockfile from disk, so check submodules out before the hash step (`submodules: true` on `actions/checkout`); when they
aren't, hashing fails, naming the submodule and saying to check it out.

### Known gaps

- Files that a named script mentions aren't followed.
- Paths in steps are looked up from the project root, so a step with a different working directory can miss its script.
- Image tags (`rust:latest`) are resolved to the digest their registry gives when the job is hashed (see
  [moving image tags](/docs/skipping/#moving-image-tags)). A private image runs its job every time, unless it's pinned
  by digest.
- Floating Rust channels and the `node` module's loose Node versions are resolved (see
  [floating toolchains](/docs/skipping/#floating-toolchains)).
- Only the `rust` module's toolchain is resolved. A toolchain a step installs itself (`dtolnay/rust-toolchain@stable`,
  `rustup toolchain install nightly` in a `run:`, `cargo +${{ matrix.rust }}` with GitHub's own matrix) hashes as the
  words in the step, so a new release doesn't rerun the job. Use the module, in a cigen
  [`matrix:`](/docs/jobs/#matrix) for one toolchain per entry.
- Toolchain pins and lockfiles go into every job, so a `yarn.lock` change reruns Rust jobs too. Modules will narrow this
  per toolchain.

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

## See a job's hash

`cigen hash --job <id>` prints the hash CI computes for a job. See [CLI](/docs/cli/#cigen-hash).
