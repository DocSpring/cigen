# Changelog

Each release's section is its GitHub release notes.

## Unreleased

### Skipping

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
- The step that puts cigen on the runner adds `.cigen/cache/`, `.cigen/skip-cache/` and `.cigen/bin/` (where an
  install job's cigen lands) to the repository's `.git/info/exclude`, so a job step that fails on untracked files
  (`git status --porcelain`, `git ls-files --others --exclude-standard`) no longer fails on cigen's own state, whether
  the job hashes its inputs or not. With `cigen_install: { job }`, jobs run `.github/cigen/prepare.sh` to put the
  downloaded cigen on `PATH`, a shared file like `install.sh`, which `cigen generate` now writes too.
- A matrix runner written `${{ matrix.OS }}` or `${{ matrix['os'] }}`, or whose value is a list of labels, is resolved
  per entry too, as GitHub resolves it. A runner group named by an expression with no `labels:`
  (`group: ${{ vars.GROUP }}`) used to count as Linux: replay counted its runs as skipping and, with
  `cigen_install: { job }`, the job took the Linux build. It now counts as a runner cigen can't resolve, so with
  `inputs` under an install job it's a generate error. A matrix `exclude` or `include` now matches as GitHub's does,
  leaf by leaf and ignoring case, so replay no longer counts entries GitHub leaves out; an include that matches adds
  only its keys that aren't the matrix's own dimensions, and a key it adds in another case replaces the earlier one.
- `cigen generate` warns once for each job without `inputs` that a job with `inputs` needs (`no_inputs_need`), saying
  how many jobs it keeps from skipping. Give the needed job `inputs` to let them skip again.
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
  that needs it (`ran_for`) and each that skipped while a job with it in its `after` ran (`skipped_while`).
- When the planner fails, is cancelled, times out or never runs, `cigen_gate` warns that skipping was off for the run,
  with a `::warning::` annotation and a note in the run's summary. The plan skips no job, and the gate still passes or
  fails on the jobs' results alone, but a broken planner no longer goes unnoticed. On CircleCI, the setup job prints a
  warning when `cigen plan` fails and the pipeline continues with every job.
- `cigen generate` warns (`GITHUB_ARTIFACT_FROM_SKIPPING_JOB`) when a job has an `actions/download-artifact` step and a
  job it needs, directly or through other jobs, checks its own pass in the job (`skip: in_job`, or a job the planner
  leaves out): when that job skips its steps it uploads nothing, and the download finds nothing. Let the planner plan
  it (`skip: planner`), which runs every job a running job needs. A download in a script (`gh run download`) goes
  unseen.
- The lines that add cigen's state to `.git/info/exclude` are shorter (387 bytes, from 603), so a job that carries
  them inline grows less, and an entry already on a line ending in CRLF counts, so a rerun no longer adds it again.

### Install

- The [quick start](https://cigen.dev/docs/quick-start/), the [setup guide](https://cigen.dev/docs/setup/) and the
  README now say to commit `.github/cigen/`, the scripts the generated steps run, with the workflows.
- Each script `cigen generate` writes beside the workflows (`.github/cigen/install.sh`, `prepare.sh`, `record.sh`,
  `act-node.sh`) starts with `#!/bin/sh` and passes `shellcheck`, so a repository's shellcheck hook accepts them;
  exclude the generated files from formatters ([set up](https://cigen.dev/docs/setup/)).

### Commands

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

### Config

- The `kache` module's `remote` shares compiles through an S3-compatible bucket (S3, R2, MinIO), with keys from the
  `KACHE_S3_ACCESS_KEY` and `KACHE_S3_SECRET_KEY` secrets. Only `save_branch` writes: on GitHub, the job names the
  `kache-write` environment (`write_environment`), whose secrets hold the write keys, only on a push to `save_branch`,
  so pull requests, schedules, `pull_request_target` and `workflow_run` get the repository's read-only keys. On
  CircleCI, every other branch reads only, and the bucket's policy is the only boundary. A fork's pull request gets
  no keys and compiles cold, and a change to the remote reruns the job. `save_branch` must be a branch name: a
  `refs/heads/` prefix is refused.

### Docs

- Blog posts, comparisons and case studies on [cigen.dev](https://cigen.dev) are served as Markdown too (add `.md` to
  a page's address), as docs pages already were, and `/llms.txt` lists them. The docs build now fails when a page has
  no Markdown copy.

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
