# Changelog

Each release's section is its GitHub release notes.

## 0.13.41

### Config

- The `deno` module installs Deno at the version the project pins in `.dvmrc` or `.tool-versions`, or in `version:`,
  and caches `DENO_DIR`: `modules: [deno]`. A line such as `2.x` resolves to the newest stable Deno release when the
  job is hashed, so a new release reruns the job, and the job installs the release its hash names. A channel such as
  `canary` or `lts` is refused. GitHub Actions only (#1086).

### CircleCI

- A job with a context that has `when:` no longer breaks the plan when an approval runs after it. The plan had listed
  the approval among the jobs that read the chosen contexts, then failed because an approval has no `jobs:` entry, so
  the setup job ran the fallback config on every push. The jobs behind the approval still hash the chosen contexts.
  An approval with a context that has `when:` is now an error (#1131).
- A job whose contexts with `when:` are all trusted no longer reads the pipeline's choice of contexts, since a trusted
  context was never in its hash. Its hash changes once, so after upgrading it runs one more time, and so does every
  job that needs it. After that it skips as before (#1131).

## 0.13.40

### Config

- The `apt` module installs Linux system packages: `modules: [{ apt: { packages: [libssl-dev, xvfb] } }]`. It caches
  the `.deb` files apt downloads, as the `playwright` module does, and installs nothing off Linux, so a matrix with
  macOS or Windows entries needs no `if:`. The package list, with any pinned `name=version`, goes into the job's hash.
  A package the mirror moves to a new version doesn't rerun the job, so pin the version when the result depends on it
  (#1085).

### CircleCI

- A job's context can depend on the kind of pipeline: an entry of `circleci: { context }` may be
  `{ name, when: { pushes, tags, pull_requests, schedules, manual } }`, attached only in the pipelines its `when:`
  names (#1119). The job keeps one workflow entry. The contexts it was given go into its hash, so a pass with a context
  never skips the job in a pipeline without it. `trust: '<why>'` leaves a context out of the hash.
- When the setup job continues without a plan, its failure message names the jobs it left out and what each was
  waiting on: a commit flag, the pipeline's kind, a comparison with main or the pipeline's contexts (#1120).
- On CircleCI, a module's unset `save_branch` now follows `default_branch`. Before, it was `main` whatever
  `default_branch` said, so in a `master` repository the `ruby`, `playwright`, `java` and `kache` modules never restored
  the default branch's cache. Changing `default_branch` changes the cache steps, so it reruns the job (#1090).

## 0.13.39

### GitHub Actions

- `github: { runner_labels: { macos-latest: macos-arm64 } }` says which platform a runner label runs on. Under
  `skip: planner`, a job or matrix entry on a mapped label is planned as that platform, so it skips without waiting for
  a runner. Its first step fails it on a runner of another platform. A label that isn't mapped is planned as before.

### CircleCI

- `cigen validate` warns about a `run` step that calls `circleci step halt` or `circleci-agent step halt`
  (`circleci_step_halt`, #1116). A halt skips every later step, `when: always` included, so the step that marks the job
  passed never runs and `cigen_gate` fails the workflow even when every job passed. The warning says to write a file
  and have later steps exit when it's there instead.
- The setup config's workflow is now named `setup`, not `main` (#1115). Named `main`, it read as one of the project's
  own workflows, and a tool that settles a commit on its workflows could treat the setup workflow's pass as the
  pipeline's. A script or tool that looks up the workflow named `main` must look for `setup` instead.

## 0.13.38

### Skipping

- A quoted value in `xcrun simctl boot`, `bootstatus`, `shutdown`, `erase` or `list` no longer makes the job always
  run, so `xcrun simctl boot "$DEVICE"` is read. Other `xcrun` tools and `simctl` subcommands are still refused.

### CircleCI

- `cigen validate` no longer gives the `needs_force_runs` warning for a job that restores a cache or attaches a
  workspace inside one of the project's `commands`, called directly or through another command.

## 0.13.37

### Skipping

- A single-quoted program or pattern of `grep`, `jq` or `tr` is read as that program's own text (#1095). cigen used to
  refuse `jq -r '.[0].name'`, `grep -E '^v[0-9]+'`, `grep 'version$'` and `tr '[:upper:]' '[:lower:]'`, since a quoted
  glob character or `$` counted as a value that might name a script. The files those commands read are still hashed,
  and a double-quoted `$` is still an expansion.
- A single-quoted `grep` pattern after a long option given its value as the next word, as in
  `grep -r --include '*.sh' 'x$' .`, is now read as the pattern. cigen used to take the option's value for the
  pattern, and refused the step.

### CircleCI

- `cigen validate` no longer gives the `needs_force_runs` warning for a job with a `restore_cache` or
  `attach_workspace` step of its own. cigen can't tell what such a step reads, and following the warning's advice would
  leave the job on a cache or workspace from an earlier pipeline.
- The `needs_force_runs` warning now says the job takes nothing cigen knows of from the need. It names both ways out:
  `after` when the job takes nothing, or the need's `artifacts` when the job takes files the need makes.

## 0.13.36

### GitHub Actions

- A matrix instance whose job ID would be 100 characters or longer is now generated with a shortened ID (#1100).
  GitHub refuses a whole workflow over such an ID, so no job ran. The ID keeps its first 74 characters and ends with a
  hash of the full ID, and `needs:` entries that name the instance use the same ID. `cigen generate` now fails, naming
  the job, on any other job ID GitHub would refuse. The docs now describe `job_name_suffix`, which sets a readable
  name for an instance.

### CircleCI

- A matrix instance whose job name would be 100 characters or longer is now generated with the same shortened name as
  on GitHub Actions (#1100). CircleCI accepted the long name. A required status check on the old name must be updated
  to the new one, and the job runs once more, since its pass was recorded under the old name.

## 0.13.35

### Skipping

- A `jq` program that loads a module no longer lets the job skip when the module changes (#1096). A module loaded
  with `import` or `include` is a file cigen didn't follow or hash. cigen now refuses a `jq` command with a library
  path (`-L`, `--library-path`), a program held in a variable, a short option cluster with `f` or `L` in it, or the
  word `import`, `include` or `modulemeta` in its arguments. A program file given with `-f` is read as well, and the
  job always runs when the file holds one of those words. `gojq` and `jaq` are refused the same way.

## 0.13.34

### Skipping

- A manifest given to `cargo` or `cross` as `--manifest-path` is read as data (#1088). cigen used to follow the
  files its text mentions as scripts. One mention could lead to a Markdown guide with a shell snippet, and then every
  later step was refused. The manifest is still an input, so editing it reruns the job.
- The `node` module no longer makes every job in a pnpm workspace run every time when a package depends on another
  member's build output by path (`"@x/api": "../../packages/api/dist"`, a `link:` to a gitignored folder). It hashes
  every tracked file of the workspace member that holds the folder, so a change to that member's sources reruns the
  job. A folder in no listed member still runs every time (#1089).

### Config

- A top-level `default_branch:` names the repository's default branch when it isn't `main` (#1087). The GitHub
  default trigger runs on pushes to it, CircleCI pipelines look a pass up under it after their own branch (and
  `trust_branch_passes` and the outputs restore use it), and `cigen replay` reads it. `cigen validate` warns
  (`default_branch_unset`) when the checkout's `origin/HEAD` names another branch and the setting is missing. A name
  git wouldn't accept is an error.

### CircleCI

- `circleci: { setup_options: { on_fail: { steps, scheduled_only } } }` runs `run` steps at the end of the setup job
  when one of its steps failed, so a scheduled pipeline nobody watches can report a failed setup job. With
  `scheduled_only: true`, the steps run only in scheduled pipelines.

## 0.13.33

### Commands

- `cigen generate --check` in a sparse checkout reads a generated file the checkout left out from git, instead of
  calling it missing.

### CircleCI

- `cigen validate` warns (`needs_force_runs`) when a job that always runs, such as a status job with `skip: false`,
  lists a job with `inputs` in `needs` and takes nothing from it. CircleCI's plan keeps every job a staying job
  requires, so the needed job ran on every pipeline, even after a pass. The warning suggests `after`, and
  `cigen explain` on the needed job names the job that keeps it running.
- `CIGEN_PLACED_JOBS` names only the placed jobs that run. A placed job that skipped on its pass used to stay in the
  list, so a `when_placed` job watching every placed job waited for one that never started. With every placed job
  skipping, the `when_placed` job is left out.
- `setup_options: { self_check: { enabled: true } }` now compares every file `cigen generate` writes, not only
  `.circleci/config.yml`. A commit that leaves `.circleci/main.yml` stale, such as a bot bumping a file the config reads
  without regenerating, fails the setup job, with a diff of each stale file. Any failure of the check fails the job.
  With `commit_on_diff: true`, every regenerated file is committed, and nothing else.
- `circleci: { trust_branch_passes: "<why>" }` lets a pipeline on `main` reuse a pass recorded on any branch for the
  same hash, such as a merged pull request's. It's off by default, since every branch shares CircleCI's cache: turning
  it on trusts every branch's code with `main`'s skips. The value must say why. GitHub Actions and a `pass_store` refuse
  it.

## 0.13.32

### CircleCI

- When the setup job can't plan, it continues with `.circleci/ungated.yml`, which left out approval jobs whose
  `triggers:` limit them to some pipelines. A job `after:` such an approval then ran with nobody approving it on a
  branch where the plan failed. `ungated.yml` now holds every approval a job in it waits for, with the edge to it. On
  `main`, a failed plan holds those jobs too, since the fallback can't tell the pipelines apart.

## 0.13.31

### GitHub Actions

- A cigen `matrix:` instance folds a condition that's constant once its value is filled in. A step with
  `if: ${{ matrix.tls == 'aws-lc' }}` used to read `${{ 'aws-lc' == 'aws-lc' }}` in one instance, which actionlint
  rejects. Now that step loses its `if:` there, and in an instance where the condition is always false the step is left
  out. Only literals and `==`, `!=`, `!`, `&&`, `||` fold; anything that reads a context stays as written.

## 0.13.30

### Skipping

- An image pinned by tag and digest (`golang:1.27-alpine@sha256:…`) is hashed by the reference as written, and no
  registry is asked. Docker pulls the digest whatever the tag says. cigen used to look the tag up and fail the hash step
  when the registry had republished it, so a routine base-image rebuild upstream broke every pipeline until someone
  edited the pin. A tag it couldn't look up ran the job every time; that job now skips.

### CircleCI

- The shallow checkout puts a branch build on a local branch of the branch's name, as CircleCI's own checkout does.
  It used to leave HEAD detached, so secret scanners that diff against the branch failed, and so did a job that pushes
  back to it. A tag build stays detached. cigen's fetch of a blob a sparse checkout left out no longer offers the local
  branch to the server (`fetch.negotiationAlgorithm=noop`), which made the fetch of a file older than the checkout's
  depth fail. GitHub planners with `checkout: sparse` share that fetch and get the same fix.
- `cigen generate` no longer fails when the `circleci` CLI on `PATH` can't validate, as inside a CircleCI job, where
  `circleci` is the agent's helper and exits without reading the config ("Broken pipe"). It warns
  (`CIRCLECI_CLI_COULDNT_VALIDATE`) and writes the configs. The CLI's verdict that a config is invalid still fails.
- A placements command that couldn't run at all (exit 126 or 127, such as a script whose interpreter isn't on the setup
  image) fails the setup job, naming the image. It used to warn and run every job as written, so the pipeline looked
  green while placing nothing. Any other failure of the command still only warns.
- A `working_directory` in the project's top-level `circleci:` block is now the default for every job, and one in a
  workflow's `circleci:` block for that workflow's jobs. A job's own value wins. Before, the project's value moved where
  cigen placed a step's `~/` paths but was never written into the jobs, which ran in `~/project`, so editing the file a
  job read could leave it skipping. A workflow's value was dropped.

## 0.13.29

### Skipping

- `toolchains: none` (on a job, a template or a workflow) says a job uses no toolchain: it hashes no root lockfile or
  pin, so a `Cargo.lock` or `yarn.lock` bump no longer reruns a job that only checks Markdown or shell scripts.
  `cigen validate` refuses it when a step, a command the job uses or a module runs a toolchain (`rustup`, `cargo`,
  `pnpm` and the rest), naming the toolchain, the word and the pin to list. A job that lists that toolchain's pin in
  its `inputs` (`/rust-toolchain.toml`) passes, and hashes the pin but not the toolchain's lockfiles. A toolchain only
  a script the step runs names is still hashed. `toolchains: []` is still refused, and its message now points to
  `none`.

### GitHub Actions

- A job on a larger runner's own label (`ubuntu-24.04-8core`) or a self-hosted pool's (`[self-hosted, linux]`) can now
  state `runner_platform: linux-x64` to be planned. `cigen validate` refused it, saying cigen could tell the platform,
  while the planner left the job out for lack of an architecture. cigen no longer reads x64 from a label it only
  guesses at (`ubuntu-24.04-arm-8core` read as x64). A stated OS the labels contradict is refused.

## 0.13.28

### Skipping

- `make X` in a step now leads the search for `$GITHUB_ENV`, `$GITHUB_PATH` and `$BASH_ENV` writes only to the recipes
  make can run for X: X's own, its prerequisites' and those of a literal recursive `$(MAKE) Y`. A write in another
  target's recipe no longer makes a later step's inputs unknown. Every line make reads as it parses the file is still
  searched. The whole makefile is read when cigen can't tell what runs: an option other than `-j`, `-k`, `-s`, `-B` and
  `--no-print-directory`, a computed or missing goal, `MAKEFLAGS` or `MAKEFILES` in the step's or the job's `env:`, an
  `include`, a `SHELL`, a pattern, suffix or double-colon rule for a target it reaches, a prerequisite with no rule of
  its own, and a few more. make also reads only the first of `GNUmakefile`, `makefile` and `Makefile` that exists, and
  so does the search.

### CircleCI

- Fixes "argument list too long" in the setup job's "Plan jobs" step on a project with many jobs. Each plan command
  listed every `after` edge as a flag, and CircleCI passes a step's command to bash as one argument, which Linux caps
  at 128 KiB. A project of about 150 jobs passed that. The job graph is now a generated file, `.circleci/graph.yml`,
  which `cigen plan --circleci-continue` reads with `--graph`, and `cigen generate --check` checks with the other
  configs. Commit it with them. The plan checks its SHA-256 (`--graph-sha256`), so a `graph.yml` that isn't the one
  the config was generated with runs every job.
- Fixes a hang in every job with a shallow checkout (`circleci: { checkout: { shallow: true } }`). The checkout wrote no
  SSH host keys and no checkout key, so on a Docker image ssh waited at its host-key prompt until the step timed out
  after 10 minutes. The shallow checkout now writes what CircleCI's own checkout writes: the published host keys of
  github.com, bitbucket.org and gitlab.com (pinned, never scanned) and the project's checkout key (`$CHECKOUT_KEY`).
  ssh runs in batch mode with strict host key checking, so an unknown host, a changed host key or a missing key fails at
  once. A local clone's Prepare
  (`local_clone:`) does the same before it fetches the mirror. It used to wait at the prompt for up to 5 minutes, then
  fetch everything.

## 0.13.27

### Skipping

- Fixes a false skip: a copy, move or extraction into the project by the workspace's own path
  (`cp -a tools/sub ~/project/x` on CircleCI, `"$GITHUB_WORKSPACE/x"`) didn't record the links it may have put there. A
  later path through one (`x/up/q.log`, where `tools/sub/up` is a link) wasn't refused. The same copy written relative
  to the project was.
- Fixes a false skip: a trusted step cigen can't read whose destination is under another user's home
  (`~circleci/project/x`) or `~+` counted as writing outside the project. It now counts as a write that may land anywhere.

## 0.13.26

### Skipping

- On CircleCI, a step that calls one of the config's own commands (`.cigen/commands/`) no longer counts as a step that
  may have written anywhere outside the project. cigen reads the command's steps in turn, as before. Since 0.13.23 a
  later command given a variable (`docker login -u "$USER"`, `docker manifest inspect "$IMAGE"`) was refused after one.
  An orb step or a `restore_cache` inside the command still counts.
- A trusted step that copies or moves into the home folder (`mv /tmp/t/tool "$HOME/.local/bin/"`) no longer makes later
  project paths read as through a link it may have made. This holds on CircleCI's cloud executors and GitHub-hosted
  Linux runners, where cigen knows where the project is, and only for a literal path that doesn't hold the project.
- Fixes a false skip: a trusted step that copied a link into the bare home folder (`cp -a /tmp/t ~`) counted as writing
  outside the project. On CircleCI that folder holds the checkout (`~/project`), so a later path through the copied link
  wasn't refused. It now counts as a copy that may land anywhere.
- In a Python, Ruby, JavaScript, TypeScript or stylesheet file, three words that run nothing no longer make the search
  for `$GITHUB_ENV` writes follow every data file the code mentions. In Python and Ruby, `conn.execute` and `executable` no longer
  read as `exec`. `line.split("|")` no longer reads as a pipe open outside Ruby and Perl. A whole `#` comment line in Python or
  Ruby is left out, unless it holds `{`.

## 0.13.25

### Skipping

- A script a step runs may check that `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` is set with
  `: "${GITHUB_ENV:?}"` and still read as the step's own writes, like the `if [ -n "${GITHUB_ENV:-}" ]` guard. The
  check may carry a literal message. One whose message holds a `$`, a backtick, a quote or a backslash may run a
  command, so the script is searched as before.
- A job that runs only on GitHub-hosted Linux runners or CircleCI's cloud Linux executors no longer follows a file name
  in another letter case when it searches for writes to `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV`. On those
  runners `sh tools/B.sh` can't run `tools/b.sh`. A word in a docstring (`changes`) no longer reaches a file such as
  `CHANGES` and refuses the job. Jobs on macOS, Windows, self-hosted runners or a runner cigen can't place still follow
  every case match.
- The search for writes to `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` no longer follows the names inside a data file
  that another file only mentions. Before, only Markdown files were treated this way. Data files are a list: prose,
  patches, tables, lock files, images and fonts, a project's `CHANGES`, `LICENSE` or `README`, and config files no
  tool runs commands from. A file with a `#!` line or an executable bit in git is a program whatever its name, and so
  is every file not on the list, including `.pre-commit-config.yaml`, `pyproject.toml` and other configs that run
  commands. A changelog named in a docstring, or a `.patch` file a `pnpm-workspace.yaml` lists under
  `patchedDependencies`, is still searched for the names, but the files it names aren't. A data file named where it
  may be run (`. ci/env`, `bash tools/setup`, any line of a shell script that isn't a comment) is followed as before.
- The search for writes to `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` reads lines joined by a trailing backslash as
  one line, as the shell does. A makefile recipe such as `pytest \` followed by `$(find tests -name migrations) \` no
  longer reads as running a computed command, so cigen no longer refuses the job for it. A backslash at the end of a
  comment, or an even run of backslashes, still ends the line.
- A `CODEOWNERS` file at the project root, in `.github/` or in `docs/` is data. When another file only mentions it,
  the names it holds aren't followed.

## 0.13.24

### Skipping

- An archive extracted by `cpio -i`, `jar x`, `python3 -m tarfile -e`, `pax -r`, `dpkg -x` or `dpkg-deb -x`, `ar xP`,
  `unrar x`, `unar`, `ditto -x`, `unsquashfs`, `cabextract`, `bsdunzip`, `lha x` or `arj x` now makes the job always run, as `tar -P` does: each may
  write a member's absolute or `..` path wherever the archive says, and none of their manuals says it strips both.

## 0.13.23

### Skipping

- A cache or an artifact restored outside the project, anywhere and not only in a temporary directory (`~/.cache/d`,
  `/opt/d`), is now checked: a later word naming a path under it makes the job always run. After a step cigen doesn't
  model, a command that names a path outside the project makes the job always run too, unless it's a utility that
  never runs its operands (`mkdir`, `cp`, `cat`, `ls` and the like). Such a step is a third-party cache
  such as `Swatinem/rust-cache`, a fork of `actions/cache`, a local action that isn't composite, a restore whose
  `path:` cigen can't place, or on CircleCI a `restore_cache` or an orb's command. Programs on `PATH` and scripts in
  the project still skip.

## 0.13.22

### Skipping

- Under `skip: planner`, a job whose hash reads a file git doesn't track (an uncommitted script a self-hosted runner's
  workspace still holds) is left out of the plan, and hashes the file on its own runner. The
  planner hashed its own runner's copy, so a job on another runner whose copy changed could skip. The job's log says
  why it wasn't planned.

## 0.13.21

### Upgrading

- Jobs that read files with a `filter` attribute (Git LFS files among them) rerun once after the upgrade, as their
  hashes are new.

### Skipping

- A filter driver's commands now count by the repository files they run, not only by their config. When a `smudge` command runs `sh tools/smudge.sh`, editing that script, or a tracked file it names,
  reruns the jobs that read the files the filter covers. Git LFS's `lfs.fetchinclude`, `lfs.fetchexclude` and
  `.lfsconfig` count too. cigen reads a driver's commands only when each line is plain words. Anything else, or a path
  git doesn't track, makes those jobs run every time.

## 0.13.20

### Skipping

- A job that needs one whose `runs-on` reads `needs`, `strategy` or `matrix` reruns when that runner moves to another
  label (#1019). The runner's job publishes what it resolved to as a job output, and the jobs that need it, directly
  or through others, hash that value. An empty value runs the job. Under `skip: planner` the planner leaves those jobs
  out, since it runs before the runner is picked, and `cigen explain` names the runner.

## 0.13.19

### Skipping

- A job that checks its own pass reruns when its expression `runs-on` resolves to another label on the same OS and
  architecture, such as a variable moving it from `ubuntu-22.04` to `ubuntu-24.04` (#1015). Before, it skipped on the
  old image's pass. The hash step gets the resolved runner through its `env:`. Jobs that need it rerun too, unless the
  runner reads `needs`, `strategy` or `matrix`.

### Commands

- `cigen replay` no longer counts a job as skipped when two commits each hashed a value used once (an image by tag,
  an unresolved action ref) in the same clock tick on different threads (#1017). Each value used once now carries a
  count unique to the process, beside its process id and time.

## 0.13.18

### Skipping

- Under `skip: planner`, a job whose runner doesn't fix an architecture is left out of the plan and checks its own
  pass, whose key names the architecture (#1013). A planned pass names none, so a self-hosted pool such as
  `[self-hosted, linux]`, `runner_platform: linux` or `macos-latest` could skip an Arm run on an x64 run's pass.
  Add `X64` or `ARM64` to the labels, the architecture to `runner_platform` (`linux-x64`), or pin the macOS version
  to plan such a job again. `ubuntu-*` and `windows-*` labels count as x64 unless they end in `-arm`.

## 0.13.17

### Skipping

- Under `skip: planner`, `cigen_gate` evaluates a job's own `if` again in its run. Before, any `if` of a job's own that
  may be false excused its skip, even when the `if` was true and a part cigen generated had skipped the job. Now an
  `if` that was true leaves the skip to the plan and the job's needs. One that was true after a skipped need runs the
  job past that skip. One that was true after a failed need runs it past a failed planner. An `if` that reads anything
  but `github` (other than `github.job` and `github.action*`), `vars`, `inputs` and the checked jobs' `needs` explains
  any skip, as before (#1009).

## 0.13.16

### Skipping

- Under `skip: planner`, a job that downloads an artifact (through `actions/download-artifact`, another action or an
  expanded step) from a job it reaches only across another job's `after:` now
  runs that job with it. Before, the plan could skip the uploader while the downloader ran, and a download with
  `continue-on-error`, a `pattern` or no name passed on nothing (#1004).

## 0.13.15

### Skipping

- A step under `trust_inputs` that cigen can't read, and that runs `ln` or `cp -s`, makes a later write through the
  folder its link may be in always run the job: under the literal folder the link's name starts with, or anywhere
  when there's none. So does one that runs `cp`, `mv`, `rsync` or `ditto` while the checkout holds a link or the job
  made one. Before, a link such a step made or copied went unrecorded, and a write through it skipped (#999).
- `cp -s` makes a link as `ln -s` does, and a later read or write of a link the job made (`ln -s /etc/hosts h`, then
  `echo x > h`) makes the job always run. Before, both skipped (#999).

## 0.13.14

### Skipping

- Build output or a download to a path built from a value cigen can't see (`go build -o "$OUT/x"`,
  `cargo build --target-dir "$X"`, `curl -o "$X"`) makes the job always run, since it may land somewhere else on each
  run. A literal path under `$RUNNER_TEMP` is still read. Before, the job skipped (#616).

## 0.13.13

### Skipping

- A path through a link that `git mv` moved or macOS's `ditto` copied makes the job always run, as one through a `cp`
  or `mv` copy did. A path under where `tar`, `unzip`, `ditto -x`, `7z` or `unar` extracts an archive does too,
  since the archive may hold links. So does a path after any other write that may make a link: a patch, a
  `git clone`, or a `git checkout` or `git pull` of another tree. Before, a write through such a link left the project
  and the job still skipped (#588).

## 0.13.12

### Skipping

- A script or a makefile that runs content cigen can't see now makes the job's later steps run. That's a pipe into a
  shell or an interpreter (`| sh`, `| python3`, `xargs sh`), an interpreter reading computed stdin, an `eval` of
  anything but literal text, or a substitution or a variable where a command or a script goes
  (`sh "$(find tools -name 'w*')"`, `sh "$f"`). Ruby, Python, JavaScript and Perl files count their pipes into a
  shell too. Before, a program reached that way could write `$GITHUB_PATH` and the job still skipped (#994).

## 0.13.11

### Skipping

- A makefile that runs a value make takes from a command or a file (`TOOL := $(shell cat .tool)`, `$(file <.tool)`,
  `TOOL != cat .tool`) now makes the job's later steps run. Before, a program named that way could write
  `$GITHUB_PATH` and the job still skipped (#992).
- A run in every workspace member now reads only the script it runs (#570). Before, every script in every member's
  `package.json` was read. This covers `pnpm -r run setup`, `npm run setup --workspaces` and
  `yarn workspaces foreach -A run setup`. A write in a member's other scripts no longer makes the job always run.

## 0.13.10

### Skipping

- The environment-file search now fails closed where a file reaches more files by a route cigen can't name (#570).
  The step then counts as one that may write `$GITHUB_ENV`, so the job's later steps always run. This covers a
  makefile's `include` by a pattern or a variable and a `Rakefile`'s `Dir[...]` load. It also covers just's `mod` and a
  run across workspaces (`turbo`, `nx` and `lerna`). A script line that names the script's own path (`$0`,
  `BASH_SOURCE`) counts unless it only prints a message. A script that sources a file by a path cigen can't see
  (`. "${D}/env"`, ``. "`pwd`/env"``) counts too.
- The search matches `GITHUB_ENV`, `GITHUB_PATH` and `BASH_ENV` in any letter case. A file name in another case
  leads to each project file it may open on a runner whose file system ignores case. A quoted name that holds a
  space (`sh "tools/my setup.sh"`) is followed too.
- A `$GITHUB_ENV` line may now hand later steps a URL built from a computed value, when the value is trimmed to safe
  characters (#586). One example is `echo "S3=http://127.0.0.1:${port%%[!0-9]*}" >> "$GITHUB_ENV"`. A plain `$port`
  is still refused, because it could hold a line break that sets any variable for later steps. The URL must start
  with a literal `http://` or `https://`, and the class may hold only `0-9`, `A-Z`, `a-z`, `.`, `_`, `:` and a final
  `-`.
- A script a step runs or sources may now write `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` when each line that
  mentions one is a line the step could write itself, as in `echo "S3_DIR=$HOME/s3" >> "$GITHUB_ENV"` (#586). Later
  steps are then read instead of refused. Any file the script leads to is still searched as before.
- A guard, `if [ -n "${GITHUB_ENV:-}" ]; then`, and a brace group of such lines with one redirect,
  `{ echo A=1; echo B=2; } >> "$GITHUB_ENV"`, now read in a step and in such a script.

## 0.13.9

### Skipping

- After a step that may install git hooks, `npm run verify`, `yarn verify` and `npm view react version` no longer
  make the job always run (#574). Any npm word starting `vers` or `veri` counted as `npm version`, which commits and
  runs the hooks. That word now counts only where it could be npm's command, so a script name after `run`, or the
  words after `view`, don't. With yarn only `version` itself counts. `npm version patch`, `npm --prefix . version`
  and `corepack yarn version` still count, and so does any command where cigen can't tell which word is npm's
  command.
- A database client's SQL is now read with the values the job's `env:` gives its variables (#980). One example is
  `sudo -u postgres psql -c "CREATE ROLE $PGUSER LOGIN SUPERUSER PASSWORD '$PGPASSWORD';"` with `PGUSER` and
  `PGPASSWORD` set in `env:`. It was refused as a value cigen can't see, so the job always ran. cigen now checks the
  SQL with the values in, and SQL that would run a program is still refused. The value must be plain text from the
  most specific `env:`, in a job whose `container:` sets no `env:`, and no earlier action or step that names `$GITHUB_ENV` or `$BASH_ENV` may have changed it.

## 0.13.8

### Skipping

- A `${{ matrix.<key> }}` in a step is read when only GitHub's `include:` entries set the key, or when a value is empty
  (#606). cigen reads the step once with each entry's value. It also reads the step with the key empty wherever a
  combination may not set it, as GitHub does. This holds for a matrix given through `github: strategy`. Such a step was
  refused before, so the job never skipped.
- A step can run a script from an artifact that a job in `needs` uploads, when the artifact was downloaded into a
  directory of its own under `/tmp` (`path: /tmp/dist`) (#605). That job's hash is in this one's, so the step is read.
  It was refused before, so the job never skipped. This holds only when every run of the job is on a GitHub-hosted
  runner, a new machine each time. A self-hosted runner may hold an earlier job's file there. A download into `/tmp`
  itself, by pattern, from another run, or followed by another action, is still refused.
- The refusals for a script run from a temporary directory, and for a path under one a cache or artifact restored, no
  longer quote a placeholder command before the step's own.
- A step that sources a committed script by a literal path before it runs anything else, as in `source tools/env`, is
  now read with the script's text in place of that line (#604). The strict reader judges the text as it judges the
  step's own: a `cd` in the script moves the commands after it, and anything cigen refuses in a step is refused there.
  The script is an input too. Before, only a script of literal exports was read, and any other made the step refused.
  A script that holds `return`, sources another script or runs `eval` is still refused. So is one that isn't
  complete on its own, such as a last line ending in `\` or an `if` it doesn't close. A trusted or set-aside
  step that sources such a script still hashes every file.

## 0.13.7

### Skipping

- A step that points a language at code in the project through a variable cigen didn't know is refused, so the job can't
  skip when that code changes (#592). The list covers `CLASSPATH`, `JAVA_HOME`, `GRADLE_USER_HOME`, `GEM_PATH`,
  `GEM_HOME`, `BUNDLE_APP_CONFIG`, `PHPRC`, `PHP_INI_SCAN_DIR`, `LUA_PATH`, `LUA_CPATH`, `R_LIBS` and R's profile files,
  `ERL_LIBS`, Julia's, Guile's and OCaml's load paths, .NET's startup hooks and roots, and a compiler's `CPATH`,
  `LIBRARY_PATH` and `PKG_CONFIG_PATH`. These are refused wherever they're set: in a step, in `$GITHUB_ENV`, as a command
  input's `name` or in a sourced file of exports.
- `LUA_INIT` and `PERL5DB` run code as an interpreter starts, so cigen refuses either one whatever its value.
- `JAVA_OPTS`, `JDK_JAVA_OPTIONS`, `MAVEN_OPTS`, `MAVEN_ARGS`, `GRADLE_OPTS`, `SBT_OPTS` and the `ERL_*FLAGS` variables
  are read like `JAVA_TOOL_OPTIONS`. Each separate word in their value must now be a flag or a path outside the
  project, so `-cp lib` and `-pa lib` are refused. So is a `-D` property whose name ends in `path` or `dirs`
  (`-Djava.class.path=lib`).

### Commands

- `cigen replay` on a GitHub config hashes commits in parallel, one worktree per core, and then decides them in commit
  order, as the CircleCI replay does (#885). Its report is unchanged. On 16 cores, replaying cigen's own last 40
  commits takes 12 s, where one core takes about 60 s.
- `cigen plan` names the step cigen can't read for a job that runs every time because of it, such as a step that runs a
  script it downloads under `strict_inputs: false` (#614). It used to say "a job it needs always runs", even for a job
  that needs nothing. `validate`'s planner warning names the step too, and `validate` gives such a job's reason once,
  where it used to give it twice ("always runs" and "never skips").

### CircleCI

- In a pipeline started with `placements.force_default`, the place step now names each job it runs in its `forced` form,
  as in "force_cloud is set, so watchdog runs in its forced form and every other job in its default form" (#971). It
  used to say every job runs in its default form.

## 0.13.6

### Upgrading

- With `strict_inputs: false`, a job whose build tool reads a build file the job wrote (`shuf a -o Makefile; make`,
  `echo … > Cargo.toml` then `cargo build`) now runs every time, as a job that runs a script it wrote does. Such a step
  was set aside before, so the job could skip. Commit the build file, or trust the step if what it writes is covered by
  the job's inputs.

### Skipping

- A step that sources a script of version pins (`source scripts/versions.sh`) no longer hashes every file in the project
  (#904). When every line of the script is a comment or `export NAME=value` with a plain value, cigen reads the step as
  if it didn't source it, and the script becomes an input of the job. Any other script still hashes every file, as
  since #903.

### CircleCI

- A `when_placed` job may have a `forced` form, which runs in a pipeline started with `force_default` under the job's
  own name (#964). A watcher that starts the pipeline again with `force_default` and cancels its own job no longer
  leaves that job's failed check red on the commit: the forced form's check replaces it.

## 0.13.5

### Upgrading

- An image pinned by tag and digest (`app:1.4@sha256:…`) now has its tag looked up too. When the tag points to another
  digest, the hash step fails and names both: update the pin. When cigen can't look the tag up (a private image it has
  no login for, no network), the job runs every time instead of skipping on a pin nobody checked. Give the image its
  login, or pin the digest alone (`app@sha256:…`), to let such a job skip again.

### Skipping

- A private image's digest is looked up with the login the job pulls it with: its `credentials` (CircleCI's `auth`),
  with `$NAME`, `${NAME}` and GitHub's `${{ env.NAME }}` read from the hash step's environment. An image with no login
  of its own takes Docker's, from `config.json` or its credential helper. A login is never printed. A login the hash
  step can't read, such as `${{ secrets.NAME }}`, runs the job every time with a warning that says why.

### Commands

- `cigen generate --check --fast` checks the generated files for a commit hook. It leaves out the warnings and the
  check of each step cigen refuses, which never change the files, and says so. On a 147-job project it takes 8 s, where
  `--check` takes 23 s.
- `generate` and `validate` walk each job's steps once per run instead of once per job that needs it. On a 147-job
  project, `generate --check` went from 112 s to 23 s and `validate` from 148 s to 40 s.

### GitHub Actions

- A private image's login written as a secret (`password: ${{ secrets.REGISTRY_PASSWORD }}`) now reaches the digest
  lookup: the generated hash step passes each such expression in its `env`, as does the planner's, under a name cigen
  derives from the expression. The secret appears nowhere else in the workflow. A job whose secret isn't set still
  runs every time.

## 0.13.4

### Skipping

- `actions/github-script`'s `script` is read as JavaScript, not shell. An apostrophe in a comment or a string no
  longer makes the job run every time. Only a script whose names are all keywords, its own declarations or a
  short list of safe globals (`github`, `context`, `core`, `JSON` and the like) is read. A computed member other than a
  digit, text such as `require` or `process` anywhere in it, or an expression outside a string literal still refuses
  the step.
- A step whose program is a quoted script path is read instead of refused: `"./tools/x.sh"` in a job, and
  `"${{ github.action_path }}/x.sh"` or `"$GITHUB_ACTION_PATH/x.sh"` in a local composite action. An edit to the
  script still reruns the job.
- `cigen validate` warns about a job without `inputs` in a workflow where other jobs have them
  (`job_without_inputs`): it runs on every commit while the jobs around it skip. The warning says to give it
  `inputs`, or to set `skip: false` on it, a new value that says it runs every time on purpose and changes nothing
  that's generated. `skip: false` is refused on a job with `inputs`, where `always_run: true` does that.

### Config

- A `.star` file can register a service with `cigen.service(name, **keys)`, so its image can come from a file the
  project reads (`repo.read(".db-version")`) and the version is written once. A change to the file reruns the
  jobs whose `services` name it, and no other job. A service defined in YAML and a `.star` file is `defined_twice`.

## 0.13.3

### Skipping

- A step refused because an earlier step ran a file that writes `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV` now names
  that file and how the earlier step reached it (`tools/setup.sh` → `tools/env.sh`, which names one), or where cigen
  lost the trail (a script run by a path it can't see).
- A download after a `cd` that leaves the project makes the job run under `strict_inputs: false` in three more forms: a
  later `cd` out of a temporary directory (`cd /tmp && cd ..`), `..` inside an absolute path (`cd /tmp/../etc`), and a
  `cd` to a variable cigen can't see (`cd "$RUNNER_TOOL_CACHE"`).
- An `env:` value that names a file whose extension cigen can't see (`SCRIPT: tools/a.${{ vars.EXT }}`, `deploy.$EXT`)
  counts as naming a script, so the step is refused, in a job and in a local composite action. Before, an edit to
  `tools/a.sh` left the hash as it was.
- A project folder a step gives a project script (`tools/check.sh tools`) is an input of the job: adding a file to it
  reruns the job, since the script may read or run any file there.
- A step whose URL or path holds a move word as part of a longer word (`https://example.com/my-cd-tool`,
  `ls build/my-cd-tool`, `/opt/source-files`) is read instead of refused.
- A composite action from another repository whose `run:` steps download what they run makes the job run every time:
  a download piped into a shell (`curl … | sh`) or run from the file it was written to, a download by a program cigen
  doesn't model, or a package runner at the registry's current version (`pnpm dlx`, `uvx`). An action's version input
  counts as pinned only when the caller's `with:` or the input's default gives a version other than `latest`. `cigen explain` names the action and the step. A job's own
  `curl … | sh` is now refused as "a download piped into a command that may run it".
- A script a task file names from its own directory is followed: make's `$(CURDIR)/scripts/env.sh` in a makefile, and
  Ruby's `"#{__dir__}/scripts/env.sh"`, `File.join(__dir__, …)` or `File.expand_path(…, __dir__)` in a Rakefile or a
  `.rake` file. Before, an environment-file write in such a script went unseen.

## 0.13.2

### Skipping

- A step that builds an image and runs it, the tag holding a variable cigen can't see
  (`docker build -t "app:${SHA}" .` then `docker run "app:${SHA}"`), is now read: the run counts as the build's
  ([#933](https://github.com/DocSpring/cigen/issues/933)). Before, a trusted step stopped being read there, and the
  build's `.` made the job hash every file. A variable set again between the build and the run is still refused.
- A step that runs `pre-commit run` or `lefthook run` now hashes the runner's config and the project scripts its hooks
  run ([#544](https://github.com/DocSpring/cigen/issues/544)). Before, editing `.pre-commit-config.yaml`,
  `lefthook.yml`, a file its `extends:` names or a local hook's script left the job skipping. A lefthook `remotes:`
  entry that isn't pinned to a commit makes the job run every time.
- Jobs now hash every config mise reads: `.miserc.toml`, each environment's `mise.<env>.toml`, and those under
  `.config/mise/`, `.config/`, `mise/` and `.mise/`, `conf.d/` included
  ([#569](https://github.com/DocSpring/cigen/issues/569)). A mise monorepo task (`mise //server:install`) counts
  `server`'s configs and pins as if a step ran there, and so does `mise -C server`. A config that `MISE_CONFIG_FILE`
  or another of mise's config settings names counts too; one cigen can't place in the project makes the job run every
  time.
- Jobs now hash `mise.lock`, `mise.local.toml` and `.mise.local.toml`, and the files a mise config's `[env]` loads
  (`_.file`, `_.source` and the directories `_.path` adds), wherever the config is
  ([#569](https://github.com/DocSpring/cigen/issues/569)). Before, editing one of them left the job skipping. A `_.file`
  or `_.source` cigen can't place in the project makes the job run every time; a `_.path` directory outside it is part
  of the machine and isn't hashed.

## 0.13.1

### Skipping

- A trusted step that builds an image from the project root and names it with a quoted variable
  (`docker build -t "app:${TAG}" .`) no longer makes its job hash every file
  ([#925](https://github.com/DocSpring/cigen/issues/925)). cigen read the build context `.` as the `.` command. Only a
  `.` in command position sources a script now, inside a command substitution too.
- A cache or an artifact restored into the runner's temporary directory is recognised in macOS's, Windows' and
  container jobs' spellings too (`/Users/runner/work/_temp`, `D:\a\_temp` on any drive, `/__w/_temp`), as well as Linux's
  ([#916](https://github.com/DocSpring/cigen/issues/916)). A later step that reads from it makes the job run every
  time, as it does on Linux.
- An `awk` program that writes a file from its own text (`print > "/usr/local/bin/x"`, `>>`) now makes the job run
  every time ([#610](https://github.com/DocSpring/cigen/issues/610)). Before, cigen let it stand, so a later step could
  run what it wrote and still skip. A `>` that compares (`NR > 1`, `if ($1 > 2)`) is read as before.

## 0.13.0

### Skipping

- An action's name is matched in any case everywhere cigen recognises one, as GitHub resolves it
  ([#475](https://github.com/DocSpring/cigen/issues/475)). Restores, checkouts and uploads already were (#668). Now
  `Actions/Checkout` and `Actions/Cache` also count as quiet post steps after an unseen `docker pull`, so they no
  longer make a later read always run.
- On CircleCI, a step that starts with `source $BASH_ENV` (or `. "$BASH_ENV"`) no longer makes the job always run or
  hash every file ([#918](https://github.com/DocSpring/cigen/issues/918)). Bash has read `$BASH_ENV` before the step's
  first command, so the line changes nothing there. It counts only as the step's first command, alone on its line, in
  a step that runs bash, and not after a trusted or non-strict step that writes to `$BASH_ENV`.
- A cache or an artifact restored into the runner's temporary directory through a path relative to the workspace
  (`path: ../../_temp/d`, or `${{ github.workspace }}/../../_temp/d`) now counts as a restore into temp. Before, a later
  step that read from it could leave the job skipping when the restored files changed
  ([#474](https://github.com/DocSpring/cigen/issues/474)). After such a restore, a word whose `..` climbs above its
  step's directory (`cat ../../_temp/d/x`), or above a variable, makes cigen refuse the step as well.

### Commands

- `cigen generate` and `cigen validate` warn when a step makes its job hash every file in the project
  ([#917](https://github.com/DocSpring/cigen/issues/917)). That happens with a trusted step that sources a script or
  runs `eval`, or one that names the project's root. The warning (`step_hashes_every_file`) names the job, the step and
  the reason, and counts the jobs that depend on it, since they rerun with it.

## 0.12.0

### Skipping

- A job that uses a local composite action that checks out submodules now hashes every submodule's pin and
  `.gitmodules`, so it runs when only a pin moves (#721). That covers an `actions/checkout` step with `submodules` in
  the action, a `git submodule` command there, and the same in an action the action uses. Before, such a job skipped.
- A step that runs a script git doesn't track is refused, so a change to that script can no longer leave the job
  skipping (#622). That covers a script outside the project or under `~` (`sh ../other/x.sh`), and a gitignored one
  that CI gets from a cache or the image (`sh tools/local.sh`, `./tools/local.sh`), whatever your own disk holds. A
  shell function's script counts where the function is called. A tool under `node_modules` still reads when an
  earlier step installs packages there (and its lockfile is hashed), and so does the file a needed job uploads
  as an artifact or the directory it uploads, downloaded anywhere but the root.

### Commands

- `cigen explain` gives each pattern a step adds its real reason and names the step
  ([#905](https://github.com/DocSpring/cigen/issues/905)). Before, every such pattern read "listed by a step's
  `compgen -G`", even `**` from a trusted step that sources a script. The reasons are a `compgen -G` glob, a glob or
  a directory a step cigen didn't read names, and a step that sources a script or runs `eval`. The JSON output has a
  new `step` field on those patterns.

## 0.11.0

### Skipping

- On CircleCI, a job can have a job in its `after` and read a cache note that only that job's `when_skipped` stand-in
  saves (#908). The note's key must end on `{{ .Environment.CIRCLE_WORKFLOW_ID }}`, with at most plain text after it,
  and no other save may match it. The dependent finds the note when the job skipped and nothing when the job ran, so
  the job it waits for can still skip. Before, `cigen validate` refused the edge (`after_consumed`).
- A `.dockerignore` with `!` exceptions narrows its build's context: the last pattern that matches a file, or a folder
  holding it, decides, as in Docker. An allowlist (`*`, then `!app`) counts only what it names. It used to leave the
  whole context counted (#901).
- A step that checks files it doesn't name is refused, so editing one of them can no longer leave its job skipping
  (#637). That covers `sha3sum -c`, `b3sum -c`, `xxhsum -c` and any `rhash` check. It also covers a signature check
  that names only the signature: `gpg --verify file.asc`, `gpg --verify-files`, `gpgv file.asc` and a bare
  `gpg file.asc`. Name the data file as well (`gpg --verify file.asc file`), and cigen hashes both.
- A trusted step that sources a script (`source env.sh`, `. ./env.sh`) or runs `eval` now hashes every file in the
  project (#903). cigen doesn't read that text, and it can change what the rest of the step reads. Before, a sourced
  `cd` or a sourced `docker` function could make a `docker build` read files the job didn't hash, so the job skipped
  when they changed.

### Docs

- The `label_env` section no longer says CircleCI has no `when_skipped` stand-in.

## 0.10.0

### Skipping

- A Docker build's `.dockerignore` narrows its context, so a file the build leaves out no longer reruns the job. cigen
  reads the file BuildKit uses: the Dockerfile's own (`<Dockerfile>.dockerignore`), else the context's. Only BuildKit
  reads the Dockerfile's own file, so a plain `docker build` that may run on the legacy builder leaves out only what
  the context's file leaves out too: use `docker buildx build` or set `DOCKER_BUILDKIT=1`. It reads plain
  paths, `*`, `?` and `**`. A `!` exception or any other form it doesn't read leaves the whole context counted, as
  before. `cigen explain` names the ignore file that narrowed each context, or the line it didn't read (#894).

### CircleCI

- `when_skipped:` works on CircleCI. When the setup job skips a job on its pass, it adds the job's stand-in,
  `cigen_skipped_<job>`, in the job's place, with the job's executor, environment and `context`. A job that waits for
  the skipped job waits for the stand-in, and the gate checks it. A pipeline whose plan fails, or that runs every job,
  runs no stand-in (#573).
- A job's `label_env` lists the `env` variables whose values only label its output, each with a reason. Their values
  leave the job's hash, so a job that passes `<< pipeline.id >>` to a results service as a build nonce can skip on
  CircleCI again. A pipeline value anywhere else in the job still counts. GitHub Actions doesn't read it yet, so a
  config that generates for it refuses `label_env` (#795).

### Commands

- `cigen analyze` has a rule, `hosted-runner-free-disk`, for `jlumbroso/free-disk-space` on GitHub's standard hosted
  Linux runners. They started with 91 GB free or more in December 2026, and the action took 108 to 163 seconds. The
  finding asks the agent to measure the job's disk use in a trial run before removing the step.

## 0.9.0

### Skipping

- A planned job that installs Python or uv hashes the release its plan hashed, and skips when its inputs haven't
  changed. Until now the plan handed the release on as `v3.12.8`, which the job hashed in place of `3.12.8`: its hash never
  matched the plan's, so it ran on every commit with a warning to report a cigen bug.
- A trusted step's comments no longer name directories. A comment such as `# first line (only).` split to `.`, so a
  trusted step at the project's root hashed every tracked file, and its job reran on any commit. A `#` counts as a
  comment only where bash starts one; text cigen isn't sure of is read whole, as before.
- A sentence in a trusted step's message no longer names a directory. A quoted message such as
  `"the cache has $n checkout(s)."` split to `.`, so a trusted step at the project's root hashed every tracked file. A
  `.` right after `)` is never a word bash reads on its own.

### Install

- The `rust` module checks Miri with `cargo miri --version`. 0.8.0 ran `cargo-miri --version`, which exits 1 when
  run by itself, so every job that added the `miri` component failed at "Install Rust toolchain".

### Commands

- `cigen replay` replays a CircleCI pipeline. For a config that generates only for CircleCI, it runs the setup job's
  own hash, flags and plan commands at each commit, with the arguments the generated config gives them, and counts
  the jobs the continued pipeline runs. A pass lasts 15 days from its save, as in CircleCI's cache, and a hit doesn't
  renew it. The report lists what it assumes: pushes only, parameters at their defaults, no placements, approvals
  approved.
- `cigen replay --expiry-days DAYS` sets how long a pass lasts, in place of 7 days on GitHub or 15 on CircleCI.

## 0.8.0

### Skipping

- A job on a GitHub-hosted Windows or macOS runner now receives the outputs of a Linux producer the plan skipped, so
  the producer no longer runs just because the job does. A Windows job restores the entry with `enableCrossOsArchive`
  and reads the tar where it lands. A macOS job unpacks with `gtar`. The job reads the entry only from a producer on a
  GitHub-hosted Linux runner. With a producer anywhere else, the producer runs whenever the job does, and
  `cigen generate` warns (#861).
- A plain variable in pytest's `-m` or `-k` expression, in double quotes, no longer stops a job from skipping:
  `pytest -m "not slow$EXTRA"`. Unquoted values, clusters such as `-vm`, and anything after `--` are still refused.

### Config

- `after_all` leaves out `when_placed` jobs. Before, a workflow with both was refused, since the `after_all` job would
  wait for a job that pipelines placing nothing leave out.
- Build jobs in two workflows may push the same image when they're the same build: the same job in all but its id and
  workflow, needing the same jobs in turn. A second workflow can then run its jobs in an image the first one builds,
  with build jobs of its own. Any difference between the two is still an error (#868).
- A job's `placements:` gives it other forms, each under a placement's name: another resource class, other `needs`,
  `after` or `steps`. The top level's `placements: { command, force_default }` says how they're chosen. `generate`
  writes each form as a job definition of its own, `<job>__<placement>`, and `cigen hash --placement` hashes it.
  A form's hash isn't the job's, so a pass under one never skips the other, and it takes in the job's own `needs` as
  well as the form's (#863).
- The CircleCI setup job runs the `placements: { command }` script and puts each job it places in its form. A
  command that fails or prints nonsense leaves the jobs as written, with a warning. The `force_default` pipeline
  parameter runs every job as written. A job with `when_placed:` runs only when a job was placed under one of its
  placements, and gets their names in `CIGEN_PLACED_JOBS`.
- The `python` module's `install: false` installs Python alone. It no longer needs a `uv.lock` or `requirements.txt`,
  and `cache` now defaults to `install`'s value, so `cache: false` isn't needed beside it.

### CircleCI

- `local_clone:` works on CircleCI. On a self-hosted runner, each job's checkout borrows objects from a mirror of the
  repository in a folder on the runner, using the same Prepare and Verify scripts as on GitHub. A placed form may set
  its own `local_clone`, so a job's form on a self-hosted runner uses a mirror there and its form on CircleCI's
  machines clones as usual (#873).
- The continued config (`main.yml`) declares cigen's own pipeline parameters, `skip_cache` and the placements'
  `force_default` parameter, so a job there can read the value the pipeline was started with. A job that starts the
  pipeline again can then pass `skip_cache` on. A project parameter with the same name is now refused. Before, its definition
  replaced cigen's without a word (#879).

## 0.7.0

### Skipping

- A local Docker action's image is looked up by digest, so the job reruns when its tag moves: `image: docker://…` in
  its `action.yml`, or each image its Dockerfile builds on. Before, a moved `FROM` tag changed nothing in the hash. A
  Dockerfile cigen can't read runs the job every time.
- A named build context that is a folder in the project (`--build-context lib=lib`, the action's `build-contexts`)
  is hashed instead of making the job run every time (#835). When the Dockerfile only copies literal paths from it
  (`COPY --from=lib crates/ /lib/crates/`), only those paths count, so a change to `lib/fixtures/` keeps the hash.
  Any other use of the name hashes the whole folder.
- The actions a composite action from another repository uses in turn are resolved to their commits, so the job
  reruns when a nested tag moves. Before, only the outer action's commit was hashed. The plan hands the nested commits
  to each job, and the job checks them again when it starts. A nested `./path`, which the runner reads from the
  calling workflow's workspace, makes the job run every time.
- cigen looks up the refs and files of actions from other repositories up to 8 at a time. A workflow with dozens of
  actions now resolves them all within the 10 seconds cigen gives these requests. Before, they ran one at a time, and
  past about 20 actions some jobs ran when they could have skipped.
- A Docker action from another repository has its image looked up by digest, so the job reruns when the image's tag
  moves, even when the action is pinned by commit. cigen reads the action's `action.yml` and Dockerfile at that commit.
  If cigen can't fetch them, the job runs every time.
- `trust_inputs` on a step that uses an image pulled by a reference cigen can't see covers that use, so the job keeps
  its hash (#857). Before, the job ran every time, though the step's own refusals were excused. The trust covers that
  step alone: an untrusted step or an action after the pull still makes the job run every time.
- `docker pull`, `push`, `tag` and `manifest inspect` accept an image reference with a variable in double quotes
  (#806). Before, strict reading refused it as another command's directory option. A pull or tag by such a reference
  makes the job run every time unless everything after it is another pull, push, tag or inspect, or a literal `echo`,
  `printf`, `true` or `:`.
- A step's image reference made of the job's named command inputs (`docker run "example/ci:base-${BASE_TAG}"`) is
  filled in with the command's output when the job is hashed. The job reruns when that image moves (#806). So is a
  `FROM` that reads one through `--build-arg`.
- A command called inside a CircleCI `when:` or `unless:` is read where it runs (#855). Before, it was read before and
  after every step, so a command that ran before a `docker pull` by an unseen reference was refused as if it ran after
  the pull.
- `changed_from_main:` works with an HTTP `pass_store` on CircleCI (#837). The store holds the baselines under keys of
  their own kind, which no pass lookup reads. It keeps one only from a push to its default branch, whatever the job
  sends. A pipeline without a token, a fork build's included, looks none up and runs the jobs.
- On CircleCI, a job in store mode with commit flags no longer fails when it has no OIDC token.

### Config

- `after_all: finished` and `after: { jobs, when: finished }` make a job wait for others whatever their result, for a
  job that reports on the run. CircleCI requires each one `terminal`, and GitHub Actions runs the job unless the run
  was cancelled. The job always runs and never gates, and nothing may depend on it. A failure it follows still fails
  the workflow and the gate (#846).
- A job's `triggers:` works on GitHub Actions. It becomes the start of the job's `if:`, read from the run's event,
  branch or tag, a pull request's base branch and a schedule's cron. A job that runs `after` a left-out job still
  runs, and the gate counts the skip as explained. Branch and tag patterns are those an expression can test: `**`, a
  plain name, `<prefix>/**` and `<stem>*`, each perhaps with `!` (#833).

### CircleCI

- A job with an approval in its `after` no longer breaks the plan in pipelines whose `triggers:` leave the approval out.
  The plan used to stop there and run every job. Now the job runs without the approval, and the other jobs skip on
  their passes as usual (#839).
- `after_approval` no longer refuses an approval upstream of an `after` job that never skips on a pass, such as one with
  no inputs. The pipeline leaves that job out only together with its approval (#839).

## 0.6.0

### Skipping

- The search for a file that writes `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` follows fewer mere mentions. A file
  that a `package.json` names only as data (`sideEffects`, `files`, the dependency maps) is searched by its own text,
  and what it names isn't followed. The same goes for a Markdown file that a Python, Ruby or JavaScript file names in
  a docstring or a string, unless the file may run it. A step that runs `npm run build` is no longer refused for a
  writer that only a bundler hint leads to.
- A container started from a name that `docker tag` gave an image is hashed by the image the tag names (#831). Before,
  cigen looked the name up in its registry. That failed and ran the job every time, or found an unrelated image, so a
  job could skip when the image it really ran had moved. A tag that may not have run first adds its source beside the
  name.
- The images a step's Docker build pulls are hashed by the digest their registry gives, as a `docker run`'s are (#808).
  That covers each `FROM`, `COPY --from` and `RUN --mount=…,from=` of the Dockerfile, so `FROM ci:latest` reruns the
  job when the tag moves. An earlier stage's name and `scratch` aren't looked up. `FROM ${BASE}` reads a global `ARG`'s
  literal default, or the literal value the build passes with `--build-arg`. Any other variable, and a Dockerfile from
  standard input, run the job every time. The `# syntax=` frontend image is looked up too.
- A named build context of the form `docker-image://<image>` is looked up in place of the name it replaces. Before, any
  named context made the job run every time, as other kinds still do.
- A compose file's `image:` entries are hashed the same way, and so is the `FROM` of each service's `build:`. Compose
  pulls a service's `image:` before it builds, so that tag is looked up unless the service's `pull_policy` is `build`
  or `never`. Every file compose merges is read together, so an override file's `pull_policy` applies.
- The search for a file that writes `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` reads only the `package.json` scripts
  a package-manager command runs. `pnpm exec eslint` runs none, and `pnpm run build` runs `build` and its hooks, so a
  writer that only another script leads to no longer refuses the step. The workspace's member packages and the
  managers' settings files (`.npmrc`, `.pnpmfile.cjs`, `.yarnrc.yml`) are searched now too.

### Config

- On CircleCI, `changed_from_main: true` runs a job only on branches that change its inputs from `main`, compared
  with the job's hash when the branch's merge base was pushed to `main`. A deploy that should go out only from branches
  that change its service no longer needs a workflow of its own (#836).
- A template or a workflow can set `toolchains` for the jobs that don't set their own (#821). A job's own list replaces
  its templates' list, and a template's replaces the workflow's. `cigen explain` says where each toolchain came from.
  `cigen validate` refuses a job whose inherited list leaves out a toolchain one of its steps runs by name
  (`unlisted_toolchain`), naming the step.
- On CircleCI, a job's own `triggers:` keeps it to some of its workflow's pipelines: `pushes: ['**', '!main']`
  for a deploy that never runs on `main`, or `schedules: [nightly]` for a nightly-only report. The setup job leaves the
  job out of every other pipeline, and the gate doesn't wait for it. GitHub Actions refuses it for now (#827).

### GitHub Actions

- The `rust` module's `toolchain: msrv` installs the crate's minimum supported Rust version, from `rust-version` in
  `Cargo.toml` (#805). A crate that inherits `rust-version` from its workspace gets the workspace's value, also when the crate is the
  workspace's root package or names its root with `package.workspace`. cigen reads
  the version when it hashes the job, so a bump to `rust-version` reruns the job and installs the new version without
  a regenerate. A `Cargo.toml` with no `rust-version` is an error that names the file.

### CircleCI

- A command's steps may use CircleCI's section tags around a boolean parameter, such as `<<# parameters.wait >>`
  and the inverted `<<^ parameters.wait >>` (#812). Before, `generate` failed with an error that said to escape the
  `<<`. cigen reads the step under each value the job's calls pass, so a file only a section names reruns only the
  jobs that turn the section on. `cigen validate` refuses a section it can't read (`invalid_section_tag`): one that
  isn't closed, is nested or holds a stray `<<`, one around a parameter that isn't a boolean of the command, one in a
  job's own steps, and a call that leaves out a section's parameter with no default.
- A failed plan no longer passes silently after a flag set by a pipeline parameter switched a job on. The setup job
  continued without that job, and only a flag the commit's subject set made it and `cigen_gate` fail. A flag set
  either way now does (#828).

## 0.5.0

### Upgrading

- Entries in a `cigen hash --cache` file are keyed on each file's index entry now, so each file is hashed once more
  after the upgrade.
- `vouch:` is removed: a step, job, workflow or top-level `vouch:` is now an `unknown_key` error that suggests
  `trust_inputs`. Replace each
  `vouch: "<reason>"` with `trust_inputs: "<reason>"`.
- `strict_inputs` defaults to `true`, so a step cigen can't read all of is now an error in `cigen generate` and
  `cigen validate` (code `refused_step`) where it used to make its job always run. A config with such a step fails to
  generate until each refused step gets `trust_inputs`, the job or project sets `strict_inputs: false`, or the job sets
  `always_run: true` (a job that runs every time anyway, with no `inputs` or with `always_run: true`, gets no error
  for a refused step). A step that fetches code or data at its latest version (a `git clone` of another repository, a
  task that pulls plugins, a download of "latest") has no honest reason to trust: set `always_run: true` on its job.
- Each split matrix job's parts run once after the upgrade, as their hashes are new. The parts lose `fail-fast`: a
  failing part no longer cancels the others.
- A runner group without `labels` (`runs-on: { group: big }`) now counts as an unknown OS, since it can hold Windows or
  self-hosted runners. The planner leaves such a job out, and under `cigen_install: job` a job on one with `inputs` is
  refused. Give the job `runner_platform`, or list the group's labels, to plan it.
- A git config key set in two files is now hashed once, at the value git reads. macOS runners set `filter.lfs.*` in
  their system and global config, and `actions/checkout` with `lfs: true` adds it to the repository's config on any
  OS. So each job with an input under an LFS filter (or another filter set twice) runs once after the upgrade.
- Each job on a GitHub-hosted Windows image under `skip: planner` runs once after the upgrade: its passes were recorded
  by its own pass check, under another key than the planner looks up.
- A workflow's own `planner:` sets only the keys it names; the rest come from the top-level `planner:`. A workflow that
  set only `checkout: sparse` used to drop back to `ubuntu-latest` instead of the top level's `runs_on`.
- As with any cigen release, upgrading changes every job's hash, so each job runs once. The speedups themselves
  aren't hashed.
- Each GitHub job's speedups step adds about 160 bytes to its workflow. A workflow of 143 to 149 planned jobs
  generated before and now fails with `workflow_too_large`. `runner_speedups: false` wins the room back. Plain jobs
  have room to spare: their skip steps now run through the skip actions, so a workflow fits 524 of them.

### Skipping

- An apostrophe in a `#` comment or inside double quotes no longer stops cigen joining the continued lines after it.
  Before, a step such as `# the engine's features` followed by `cargo build \` and a continued line was refused.
- A line continuation inside single quotes after a double-quoted apostrophe (`echo "it's" 'a \` and a next line) is no
  longer joined: the shell reads the backslash as it is, and cigen now does too.
- After an ANSI-C quote (`$'…'`), a `${…}` with a quote or escape inside, or a here-doc, cigen joins no more continued
  lines in the step, so a continuation after one is refused.
- A job that extracts a needed job's artifact can skip when another job in the run uploads under the same name with
  `actions/upload-artifact` v4 or later and no `overwrite: true`: from v4 on, such an upload can't replace the
  artifact. The needed job's own upload must be certain to make it (v4 or later, no `if:` or `continue-on-error`,
  `if-no-files-found: error`), and the downloading job's `if` must not run it past a failed need.
- A local composite action in another job counts as uploading only by its own upload steps, read from the project when
  the job is hashed (also under a checkout's `path:`). Before, any local action made every same-run artifact
  untrusted.
- An upload in a job with a cigen `matrix:` counts against its own name when that name uses no matrix value (Mastodon's
  `test-search` uploads `test-search-logs` on failure). Before, cigen read any upload from such a job as one that might
  take any name, so no job that extracted a same-run artifact could skip in that config.
- Another job's upload named by a command's parameter (`name: << parameters.name >>`) may take any name, so a job that
  downloads a same-run artifact and extracts it is refused, as for any upload cigen can't name. Before, cigen read the name as that literal text, and the download skipped when
  the other job's upload of the same name changed.
- A step that writes a fixed `unset` line to `$BASH_ENV` (`echo "unset NODE_ENV APP_ENV" >> "${BASH_ENV}"`) no longer
  makes the job always run. The line may name only plain variables. Unsetting `PATH`, a startup or directory variable
  such as `BASH_ENV` or `CDPATH`, or an `LD_` variable is still refused, and so are `unset -f` and a name with an
  expansion.
- A brace group in an input glob (`src/{a,b}/**`) stands for each of its alternatives, in includes, excludes, input
  groups, `hash --pattern` and Starlark's `repo.glob`. Before, git read the braces as plain characters, so the glob
  matched nothing and a job whose inputs used one skipped when those files changed (#687). A group inside another, or a
  brace without its pair, is now an error. So is a pattern that matches nothing through its braces but names a file with braces in its name
  (`lit/{x}.txt`): write `lit/\{x\}.txt` for that file.
- A job whose checkout sets `submodules` can skip. Its hash reads every submodule's pin, whatever its `inputs` say, so
  it runs when a commit moves one, or edits `.gitmodules`. Before, such a job ran on every commit. A step that runs
  `git submodule` under `trust_inputs` counts the pins too. `cigen explain` lists each pin as a `submodule pin`.
- A checksum tool after a pipe is read: `cat db/schema.sql | shasum` and `sha256sum` and its kin with no argument (or
  `shasum -a 256`) print a digest of what the pipe carries and open nothing. With `-c`, a file or any other flag the
  step is still refused, since the tool may open files cigen doesn't hash.
- A checksum check of a checklist file is refused (#620): `sha256sum -c vendor/SHA256SUMS`,
  `sha256sum -c < vendor/SHA256SUMS` and `{ sha256sum -c; } < vendor/SHA256SUMS` (and `shasum`, `md5sum`, the other
  `*sum` tools and `cksum`, through `sudo` or `!` or not, and a long option's prefix such as `--ch`) read the files the
  checklist names, which cigen doesn't hash, so a change to one left the job skipping. It's a `refused_step` error
  under `strict_inputs`; the help says to write the sums into the step or add `trust_inputs`.
- A cloud copy to `file://ci/gen.sh` (`gsutil cp`, `gcloud storage cp`) counts as writing `ci/gen.sh`, so a later
  command that runs it reruns the job when the bucket's copy changes. Before, `file://` was read as a remote.
- A cloud copy whose destination climbs out of the project (`aws s3 cp s3://b/x $GITHUB_WORKSPACE/../x`) makes the
  job always run, as a `cp` there does.
- cigen reads each step of a local composite action as a step of the job. A `run:` that makes a job step always run,
  such as `curl -fsSL https://example.com/i.sh | sh` or a download to `~/.npmrc`, now does the same inside an action.
  Before, only the action's files were hashed, so a job could skip while its action fetched something new. The error
  names the action's file and step. `${{ inputs.<name> }}` reads as the caller's literal `with:` value or the input's
  literal default (#722).
- `git submodule update --remote` makes the job always run, even with `strict_inputs: false`: it may move a
  submodule past its pin, to a commit nothing in the commit holds. So does a `git submodule foreach` whose command can
  move one (`git pull`, `git checkout main`). Other `foreach` commands (`git clean -ffdx`, `git lfs pull`) are set
  aside as before.
- A job counts every submodule's pin when it runs `git submodule` after git's global options too
  (`git -c protocol.file.allow=always submodule update --init`).
- A compose command's services (`docker compose run`, `up`, `create`, `watch` or `build`, `docker-compose`,
  `podman compose`, `podman-compose`, `nerdctl compose`) now hash the compose file and every project file it hands
  them: bind mounts, local bind volumes, build contexts and Dockerfiles, `env_file`s, `configs` and `secrets` files,
  `run`'s own `-v`, and the `.env` and `--env-file` files that fill its variables. Editing one used to skip the job
  (#632). Compose builds are read too, where they used to make the job always run. `COMPOSE_FILE` and
  `COMPOSE_ENV_FILES` are read from a literal in `env:` (a CircleCI job's `environment`, its first docker image's and its executor's too); set anywhere else, and with a compose file cigen can't find or place, `include`, `extends` or a
  remote build context, the job always runs.
- A job's GitHub `container:` and `services:` volumes and `-v` options, a top-level service's, a `docker://` action's
  `args` naming `/github/workspace`, `docker cp` into a container, `nerdctl run`, `create` and `cp`, and a `docker run`
  inside `sh -c` (past options such as `-o pipefail`) are read like `docker run`'s mounts, past each tool's global
  options. Each used to skip the job when the file it handed over changed (#636).
- A CircleCI job's `circleci: { environment }` is now checked like its `env:`: a shell variable such as `BASH_ENV`
  set there makes the job always run, as it does in `env:`.
- A copy, move or hard link of a symbolic link is a link too (#580). `cp -P`, `cp -a`, `mv`, `rsync -a` or `ln` of a
  link the checkout has (`tools/up -> ../..`), or a copy of a folder holding a link, the checkout's or the job's, then
  a later step writing through the copy (`echo hi > up4/x.log`), wrote outside the project while the job skipped.
  Such a path now makes the job always run. A source under a link or a submodule, or one holding a submodule, counts
  as holding links. A link the job makes is matched in any case, as a macOS or Windows disk reads it.
- A container given part of the project (`docker run` or `create`, or `podman`, with `-v` or `--volume` of
  `$GITHUB_WORKSPACE`, `${{ github.workspace }}`, `./app`, or on CircleCI `~/project`) now hashes every file under the
  mounted folder or file, so editing a script the container runs makes the job run. It used to skip (#619). A mount
  whose source cigen can't place or that may hold the checkout (`/`, `$HOME`, a runner's work folder, a Windows
  drive, a `..` from outside the project, a committed link out of it), and `--volumes-from`, make the job always run.
- A Docker run or build inside a command substitution is read like one outside it: `CID=$(docker run -d …)`, or
  `IMG=$(docker build -q ci)`, which used to skip when its context changed. A `)` in quotes inside `$( )` no longer
  ends it early.
- The search for `$GITHUB_PATH`, `$GITHUB_ENV` and `$BASH_ENV` writes reaches further (#529). It follows every file a
  script names, however deep, including one by the script's own directory (`$(dirname "$0")/b.sh`,
  `$GITHUB_ACTION_PATH`); a nested script by a directory cigen can't see makes the job always run. It reads the files
  of a task runner the step or a nested script runs, in each directory it may run in (`cd sub; make`,
  `npm --prefix sub run`, `npm -w`): a `Makefile`, a `Rakefile` with `rakelib/` and Rails' `lib/tasks/` (for `rake`,
  `bin/rake` and `bin/rails`), a `justfile`, a `Taskfile.yml` and a `package.json`. A local composite action's steps
  are read in order, nested local actions included: a write there (or `::add-path::`) changes the job's later steps,
  and a step of the action after it makes the job always run.
- A file a step reaches that isn't UTF-8 is read too (#529): as Latin-1, and when it holds a NUL as UTF-16 of either
  byte order at either alignment, each reading searched and its names followed (a script with a NUL, a UTF-16
  PowerShell script, a compiled helper, a `.pyc`). An image or fixture that holds none of the names leaves the job
  skipping. Compressed files (`.jar`, `.zip`, `.gz`) aren't searched.
- A nested script's names and task runners are looked up where the step runs it too: after `cd sub && sh ../tools/a.sh`,
  `make` in `a.sh` reads `sub/Makefile` (#529). So are those of every file reached after a nested file moves
  (`cd sub; sh ../tools/b.sh` in a script, a `Makefile` recipe or a `package.json` script, `make -C sub`,
  `npm --prefix sub`, `uv --directory sub`, `env --chdir sub`), all the way down, and a move to a directory with a
  variable, a command substitution or a home directory's `~` in it (`cd "$D"`, `make -C $(SUBDIR)`, `cd ~/src`) makes
  the job always run.
- A file inside a submodule that a step or a nested script runs, named directly or through a tracked link, makes the
  job always run (#529): cigen doesn't read inside a submodule.
- `PERLLIB`, perl's older name for `PERL5LIB`, is read as a library path, and `PERL_USE_UNSAFE_INC`, which puts `.` in
  perl's `@INC`, makes the job always run, in a step's environment, inline or written to `$GITHUB_ENV` (#529).
- A blob fetch that git refused before reading the object IDs (it failed at once) is retried with
  `CIGEN_CHECKOUT_TOKEN`, like any other failed fetch: the closed pipe had ended the fetch without the token's try.
- Any git command (or `hub`, or `gh pr checkout`) after a command that may install git hooks now makes the job always
  run, in the same step or a later one (#533). Before, `pre-commit install`, `npx husky` or an `npm ci` whose `prepare`
  script runs husky, then `git commit`, skipped though the hook script wasn't an input. Both are read through wrappers
  (`env`, `sudo`, `timeout`, and any program that may run the ones after it, like `flock`) and launchers (`npx`, `uvx`,
  `poetry run`, `corepack`); any `npm`, `pnpm`, `yarn` or `bun` command counts, since a script it runs may run husky,
  except an install with `--ignore-scripts`. The node module's install, a local action that installs and
  `pnpm/action-setup` with `run_install` count too. `npm version` and `yarn version`, which commit with hooks, count as
  git commands.
- A file committed with CRLF line endings, hashed from the disk under `core.autocrlf` (outside CI, or where the checkout
  check failed), no longer hashes as the LF version another commit stores. `git hash-object` converts without reading
  the index, so a file `git diff` finds unchanged now takes the index's object ID (#736).
- A command input takes `reads:`, the globs of the project files its command reads. They count as the job's file
  inputs, and a sparse planner checkout holds their folders. Under `planner: { checkout: sparse }` every command input
  needs it: the plan used to run the command without the files it read, so a change to one of them could skip the job.
- The strict reader reads three forms from Immich's CI that it used to refuse. Inside a `for` loop over literal
  numbers, arithmetic on the loop's counter is a number (`sleep $((attempt * 15))`), and `sleep` takes any argument. `pnpm exec` and `pnpm dlx` leave the words after their program to it, so
  `pnpm exec playwright install chromium --only-shell` no longer reads as a pnpm option. A `tee` may write a file
  under `$RUNNER_TEMP` named literally, and `cat`, `grep`, `head`, `tail` and `wc` may read it back once the same step
  has written it in full, by a write that always runs, from its own commands' output. A file there from an earlier
  step, an action or a download (through any later command of its pipeline) is still refused.
- Command inputs (#242): an `inputs` or `input_groups` entry `{ command: date -u +%F, name: TODAY, timeout: 10 }` puts
  the SHA-256 of what the command prints into the job's hash, so a value that moves without a commit (a date, another
  project's latest release) reruns the job. Under the planner the plan runs each command (per timeout) once and hands
  each job its output, and `name:` gives the job's steps the hashed value. A command that fails, prints nothing, times
  out or prints more than 1 MiB (64 KiB with `name:`, which travels through GitHub's job outputs) makes the job run.
  Refused: an empty command, `${{ … }}` or `<< … >>` in it, a timeout outside 1 to 60, a bad name, one starting
  `CIGEN_`, `GITHUB_` or `RUNNER_`, `NODE_OPTIONS` or `CI`, a name that changes which programs later steps run
  (`PATH`, `BASH_ENV`, `LD_PRELOAD`, `CC` and their kin), a name used twice or set by the job's `env:` or on a job
  that always runs, and a job on Windows.
- Strict reading takes a quoted value cigen can't see as the argument of `docker push` and `docker image push`, since
  it's an image reference. So `docker build -t "$IMAGE" . && docker push "$IMAGE"` no longer needs `trust_inputs`.
  Every other docker command is still refused with such a value.
- Files Ruby and shell scripts load (#631): the scripts a step runs and the files `inputs` name on their own are read
  for `require_relative`, `require "./…"`, `load` and `autoload` (with a literal path or one built from `__dir__` or
  `File.dirname(__FILE__)`), and for `.` and `source` of a literal path or one from the script's own directory. What
  they load is hashed as a derived input, followed however deep, so an edit to a helper a job's script loads now
  reruns the job. A load that climbs out of the project into the repository round it counts too, and a
  `require_relative` whose path cigen can't work out makes the job run. `cigen explain` lists each as "loaded by" its
  source.
- A loop of symbolic links where a step's script or a load leads no longer crashes cigen with a stack overflow.
- A refused step never makes a job always run silently any more: it's an error under `strict_inputs`, or, with
  `strict_inputs: false`, set aside with a warning, and the job hashes its inputs and what cigen detects, so it can
  skip. A trusted step no longer refuses the steps after it for what cigen can't follow in it (a write it can't name, an
  environment file, git hooks), so a later `uses:` step, `- modules:` step, module end-of-job step or `$GITHUB_ENV`
  mention needs nothing. What cigen does follow in it (files written by name, links made) is carried as from any step,
  before the refused command and after it: a later step that runs a named download or a path through such a link is
  refused on its own, trusted, set aside or neither. That includes the refused command's own write
  (`curl -o a.sh && curl -o b.sh`), a download sent to a file by `>` or `tee` (`curl … > /opt/x.sh`), the file name a
  download takes from its URL (`curl -O`, `wget URL`), a cloud
  copy's `file://` or out-of-project destination, and each place a downloader cigen doesn't model may write
  (`fetchtool -qO ci/gen.sh URL`). A line cigen can't split into commands (`<<<`, `<(…)`, `|&`) is read a piece at a
  time between its `;`, `&&`, `||`, `|` and `&`.
  `cigen validate`'s help lists what a trusted step leaves unfollowed and says to declare in `inputs` what it then
  reads.
- Setting aside (`strict_inputs: false`) is for text cigen can't read. A step cigen reads and knows runs a file it
  never saw makes its job run every time even then, with `job_never_skips` and `cigen explain` naming the file: one an
  earlier step or the same one wrote (`apt-get -c` on a settings file it wrote included), a path through a symbolic
  link the job made, a script in a temporary directory, what a pipe hands a shell (`curl … | sh`), and a local action
  whose steps run a file an earlier step wrote. So does a download to, or an in-place edit of, a file outside the
  project (`curl -o ~/.npmrc …`, `curl … > ~/.npmrc`, `wget -qO- … | sudo tee /etc/apt/…`, `curl -o ../x.cfg`,
  `sed -i … /etc/…`, a downloader cigen doesn't model), since what it leaves can differ between runs with the same
  hash, even after a part of the step cigen can't read (a here-doc, an `eval`).
- A step refused only because an earlier step left something cigen can't follow (a write to a file it can't name, such
  as `cp a.json a-${{ job.check_run_id }}.json`, a script that writes `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV`, or
  git hooks it may have installed) is blamed on every earlier step that left it, in one error each, where
  `trust_inputs` goes (#595). Each error says cigen can't follow what the step leaves for later steps, quotes the write
  cigen couldn't name and names the later step. Trusting each step it names is enough: the trust isn't reported as
  unneeded.
- A local action whose steps run git after an earlier step may have installed git hooks is blamed on that earlier
  step too, as a `run:` step is.
- An artifact download cigen can't list (from another run, a third-party action, a name no needed job uploads) is such
  a writer too: a later step refused for it names the download step, which can take `trust_inputs`. When every writer
  named is trusted and the step is still refused, it holds its own error, so a trusted step never covers what another
  step left.
- A step in a `matrix:` job whose text differs per entry is one origin: one error, and one `trust_inputs` covers every
  entry.
- Steps are read in the order they run: a command's steps are read where the job calls it, so a command used last in
  the job is read last, and only steps after a write are refused for it (#595). Before, commands were read after all of
  the job's own steps, in name order. A command named elsewhere than as a step (inside a `when:`, in a parameter's
  value) is read both before and after every step.
- A download into `$RUNNER_WORKSPACE`, `${{ runner.workspace }}`, `$(dirname "$GITHUB_WORKSPACE")` or
  `$(realpath ..)` makes the job always run, even with `strict_inputs: false`. So does a download after a `cd` above
  the workspace root (`cd .. && curl -o x URL`). Before, the step was set aside and the job could skip after what the
  URL served changed.
- A brace group bash leaves as written, with no comma or `..` (`xargs -I{}`, `a{}b`, `{name}`), is read as text. Before,
  it made the job always run as "a brace expansion other than literal alternatives".
- A local action used through a checkout's subdirectory (`uses: ./src/.github/actions/up` under
  `checkout: { path: src }`) is read from the project's `.github/actions/up` (#693). Before, cigen looked for it at
  `src/.github/actions/up`, said it couldn't place it, and made the job unhashable.
- The search for a script that writes `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV` no longer follows the file names in
  a Markdown file that another file names only in comments. A comment in a rake file that names a doc, which links to
  notes that mention `$BASH_ENV`, no longer refuses every `rake` step. The doc's own text is still searched. A doc
  named on any line that isn't a `#` or `//` comment, or one the step names, is followed as before.
- A mixed-OS GitHub matrix is split in more cases: a job that reads another need whose id starts with the matrix job's
  (`needs.test-mypy` beside `test`) no longer keeps it whole, and neither do entries that show different keys when the
  job's `name:` has an expression. Values that would give two parts the same job id (`3.12` and `3_12`) keep the matrix
  whole, where generating failed before.
- When a job that reads the matrix job's `needs` context keeps the matrix whole, the `mixed_os_matrix` warning points
  at `cigen_gate` or `after` in place of a cigen `matrix:`.
- A `}}` inside a quoted string in an expression (`${{ format('{0}}}', needs.test.result) }}`) no longer hides the
  `needs` read after it, so a mixed-OS matrix that job reads stays whole.
- The warning for a mixed-OS matrix left whole because a part has a step cigen can't read suggests `shell: bash` or
  `trust_inputs`, rather than a cigen `matrix:`, which hits the same refusal.
- Under `skip: planner`, cigen splits a job whose GitHub matrix runs on more than one OS into a job per entry, which
  the planner skips on its own. Each part has the check name GitHub gave its entry, and a job that needs the matrix job
  needs every part. A matrix the split would change for the workflow (`outputs`, a dependent reading its `needs`
  context, `max-parallel`) stays whole, and the `mixed_os_matrix` warning gives the reason.
- A job that reads a mixed-OS matrix job's `needs` context with spaces in the expression (`toJSON( needs )`,
  `needs . test . result`) or passes `needs` whole now leaves the matrix whole, as one without spaces does. Splitting
  it would have changed what such a job reads, such as an alls-green check's result.
- A mixed-OS GitHub matrix with a part that has a step cigen can't read, such as a multi-command `run:` with no
  `shell` on Windows, stays whole with a `mixed_os_matrix` warning, where generating failed.
- With `strict_inputs: false`, a download into the step's directory makes the job always run after a `cd` to the home
  directory or to an absolute path that isn't a temporary directory (`cd ~`, a bare `cd`, `cd /etc`). So does one in a
  `working-directory` or `defaults.run.working-directory` outside the project (`..`, `${{ runner.workspace }}`), and
  one sent there with `>` or `tee` after `cd ..`. Before, the step was set aside and the job could skip after what the
  URL served changed (#746).
- A job that runs a package runner without an exact version now always runs. `pnpm dlx`, `yarn dlx`, `pnpx`, `uvx`,
  `uv tool run`, `pipx run` and `uv run --with` fetch the registry's current version, which no file the job hashes
  holds. Before, all of these were read, so a new release could leave the job skipping on an old pass (#715).
- `npx`, `npm exec` and `bunx` of a package without an exact version read only when a `package.json` where the step
  runs declares it and the job installed it earlier, in that directory or at a workspace root above it. npm runs the
  copy in `node_modules`, and fetches the newest release when there isn't one. The job then hashes the lockfiles of
  that directory and the ones above it, so a subdirectory's lockfile counts too. A range or a tag (`npx eslint@^9`)
  makes the job always run.
- `cigen replay` and the local `cigen plan` count a producer whose `artifacts:` every running job that needs it
  restores as able to skip, as the generated GitHub planner plans it. Replay's report says so ("skipped while `test`
  ran: they restore its `artifacts:` from its pass", `restored_while` in JSON).
- The GitHub planner plans jobs on GitHub-hosted Windows images (`windows-latest`, `windows-20xx`, `windows-11-arm`).
  It hashes them with the runner's line-ending setting (`core.autocrlf=true`), so they skip without starting a runner,
  and the jobs they need can skip too. Self-hosted Windows runners, runner groups and Windows jobs that set
  `core.autocrlf` or `core.eol` themselves still check their own pass.
- `cigen generate` and `cigen validate` warn about a job under the planner whose GitHub matrix runs on more than one OS
  (`mixed_os_matrix`). The planner leaves such a job out, so each entry gets a runner on every push; a cigen `matrix:`
  plans each entry on its own.
- Under `skip: planner`, a planned job that runs GitHub's own matrix and uploads artifacts runs every entry's steps
  when the plan runs a job that downloads from it. Its entries used to find their own pass, skip their steps and upload
  nothing, so the download failed on a commit that changed only the downloader's inputs (#608). They now look their
  pass up only when the plan skips every downloader, and never when the planner leaves one out. The warning that told
  you to give such a job a cigen `matrix:` is gone.
- A step that only reads a project file (`cp .env.test .env.development`, `grep A .env.test`) no longer counts as
  running the scripts the file names, so a comment that names one writing `$BASH_ENV` doesn't refuse the steps after
  it. This applies to `cat`, `cp`, `grep`, `head`, `tail`, `wc`, `diff` and `cmp`, in a pipeline of those alone. A
  file sourced, run, piped into a shell or named anywhere else is still searched.
- A regex in a Ruby input that matches load calls (`/require_relative\s+['"]/`) no longer reads as a
  `require_relative` cigen can't work out. Before, every job that hashed the file never skipped. A call cigen can't
  read, such as one continued onto the next line with a backslash, still makes its job run.
- A job's hash covers the files its Rust sources compile in with `include_str!`, `include_bytes!` or `include!` from
  outside what the job already hashes (#554): a literal path from the source's directory, or
  `concat!(env!("CARGO_MANIFEST_DIR"), "/…")` from the crate's, and in a file compiled in with `include!`, from its own
  directory. Before, a job whose inputs were the crate's folder
  skipped when only such a file changed, and an `inputs` list naming them went stale as code started or stopped
  including one. One that leaves the project makes the job always run. `cigen explain` names each as "compiled in by"
  its source. A job whose sources compile in such a file hashes differently once after upgrading.
- A job that lists `toolchains` no longer hashes the pins of other families' toolchains in `mise.toml`, `.mise.toml`
  and `.tool-versions` (#555): a Rust job no longer reruns when `mise.toml` pins a newer Node, in any spelling
  (`nodejs`, `asdf:…/asdf-nodejs`). Every other pin (a package, any other tool) and every other part of a mise file
  still counts, and a job whose steps run `mise` keeps every pin. A job without `toolchains` hashes the whole of each
  file, as before; a narrowed job whose project has one of these files hashes differently once after upgrading.
- On GitHub, a job that checks its own pass runs its skip steps through two local composite actions that
  `cigen generate` writes beside the workflows, `.github/cigen/skip-start` and `.github/cigen/skip-end` (#628). The job
  carries one `uses:` step for each, in place of six steps, and its own steps a shorter condition. A skippable job takes
  about 1,600 to 2,300 fewer bytes of the workflow, so a large project stays under GitHub's 512,000-byte limit. The skip
  decision is unchanged: only an exact hit skips, a scheduled run never does, and only a passing run under a recording
  trigger records. The workflow passes `skip-start` a digest of both files, and a missing or edited action fails the job
  rather than skip it; the digest goes into the job's hash, so every such job runs once after upgrading. Commit
  `.github/cigen/` with the workflows, and leave it out of formatters (add it to `.prettierignore`); generate every
  config in a repository with the same release, since they share the actions. A job on Windows, one whose `checkout:`
  sets `ref`, `repository`, `path`, `sparse-checkout` or `filter`, and the entries of a planned GitHub matrix still
  carry the steps inline.

- In a job that uses the skip actions, the skip steps' outputs are `skip-start`'s, under the step id `cigen`: `run`,
  `job_hash` and `hit`. A step of yours that read `steps.job_skip_cache.outputs.cache-hit` gets an empty value there;
  read `steps.cigen.outputs.hit`. A read of `steps.compute_hash.outputs.<name>` is rewritten for you.
- A job whose config changed since its workflow was generated now runs and records no pass a later run uses, with a
  warning to run `cigen generate` (#671). That covers an edited `.cigen/`, a data file a `.star` script reads, and
  every job that needs a stale job. Before, the stale workflow ran the old definition and recorded its pass under the
  new one's hash, so the job skipped once the workflow was regenerated and the new definition never ran. Jobs whose
  definitions didn't change still skip. Every generated hash step and planner job list now carries the job's
  definition digest.
- A container a step starts with `docker run` or `docker create` (or `container run|create`, `podman`, `nerdctl`) now
  hashes its image by the digest its registry gives, as the job's own image does. Before, a step running
  `docker run ci:latest make test` had the same hash after `ci:latest` moved to a new image, so the job could skip on a
  pass from the old one (#807). A reference with a variable, or a run option cigen doesn't know, is refused under
  `strict_inputs`, and runs the job every time without it. When a `docker build` that surely ran earlier in the job
  tags the image, cigen doesn't look the tag up: the build's inputs cover it. A Dockerfile's `FROM` and a compose
  file's `image:` entries aren't resolved yet: pin those by digest (#808).
- The strict reader reads three common steps it used to refuse (#613): a checksum check of downloaded files
  after `echo` (`echo "<sum>  $RUNNER_TEMP/tool.tgz" | sha256sum -c`, every file under `$RUNNER_TEMP` or `/tmp`), a
  lookup through `command` (`command -v tmux || …`), and `$RUNNER_TEMP` at the start of an argument to a script the
  project holds, with no glob (`scripts/collect "$RUNNER_TEMP/out"`). A checklist from a file, or naming a file in
  the project or under `$HOME` (where GitHub-hosted runners check out), `sha256sum` without `-c` before `sh`,
  `command ls`, a script named by a variable and `docker run -v "$PWD/…"` are still refused.
- A file reached through a task runner's files (a `Makefile`, a `Rakefile`, `lib/tasks/*.rake`, a `justfile`, a
  `Taskfile.yml`, a `package.json`, and what they name) counts as writing `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV`
  only when its text does. Before, a script there run by a computed path (`sh ${dir}x.sh`), or a `cd` to a computed
  directory, made every `rake` step, and every step after one, unhashable: on Discourse, every job.
- A trusted step that names `.` under its own `working-directory` (`pip install -e .` run by a program cigen can't
  read) hashes that directory, `<dir>/**`, rather than every file in the project (#692). The root was counted as
  well, because the job starts there, so such a job ran on every commit. A step that may change
  directory (`cd`, `eval` and the like) still hashes `.` from every directory it may be in.
- More writes count before a later step runs something (#512): `gh release download`, `gh run download` and
  `pip download` write files cigen can't list, and so does `actions/download-artifact` with `run-id`, `repository`,
  `github-token` or `pattern`, with no `name`, by a name no job this one needs uploads, or a third-party downloader
  (`dawidd6/action-download-artifact`). A
  build tool after an earlier step wrote a file it reads unasked (`make` after a `Makefile`, `go` after a `.go` file,
  `cargo` after a `.rs` file) is refused. A cache restored into the project, and an artifact from a job
  this one needs, leave the job skipping: the docs now say a cache's key is taken as given.
- More downloads, checkouts and installs count as writes cigen can't list (#512): `gh repo clone`, `gh pr checkout`,
  `gh gist clone`, `gh repo fork --clone`, `pip install -t`, `aria2c`, `http --download`, `curl -K`, `svn checkout`,
  `export` and `switch`, `hg clone` and `pull`, `cargo vendor`, `cargo install --root`, `go get`, `go mod vendor`,
  `go work vendor`, `apt-get download`, `cmake --install --prefix` and `make install DESTDIR=`, after global options
  too (`hg -R r pull`) and with a short option in a cluster (`pip install -qt`, `curl -sK`).
- Extracting the archive a needed job uploaded as its artifact (`path: dist/app.tar.gz`, downloaded by that `name:`,
  then `tar xzf app.tar.gz` from the root) is no longer refused (#512): its files come from a job whose
  hash is in this one's. Artifact names are compared as the literal names they become: `${{ matrix.os }}` put in from
  each combination GitHub runs the job with (`include` and `exclude` as GitHub reads them), and any other expression but
  `github.sha` and the run's numbers makes the download a write cigen can't list. So does a job outside the needed ones
  that uploads a name the download may take (in any case, any version, with `upload-artifact`, its sub-actions,
  `upload-pages-artifact` or any local action; a name from a matrix with `include`, `exclude` or values that aren't
  strings may be any), since a needed job may upload nothing, and another command naming the archive before
  it's extracted.
- More downloaders are writes (#634). A copy from cloud storage into the project (`aws s3 cp`/`sync`, `gsutil cp`,
  `gcloud storage cp`, `rclone copy`/`copyto`/`sync`, `azcopy copy`, `az storage blob download`) and `axel -o` count
  as a download, so a later step that runs what they fetched makes the job always run; an upload doesn't. Outside the
  project, these, `aria2c -d`/`-o` and HTTPie's `--download -o` make the job always run, as `curl -o` does.
- Any other program given a URL and an output option (`-o`, `-O`, `-qO`, `-d`, `--output`, `--out-file`, `--save-to`,
  `--dir`, `--dest` and the like) or any later word that isn't an option (`helm pull URL -d charts`,
  `npx degit https://github.com/o/r ci`) makes the job always run, since cigen can't tell where it writes, and so does
  a subcommand of `aws`, `az`, `gcloud`, `gh`, `pip`, `go` or `cargo` cigen doesn't model. These skipped before. Some
  commands that write nothing now always run too (`kubectl --server=URL get pods`, `lychee URL docs`).
- HTTPie's and xh's `-o` into the project, `wget2`, `gsutil cp` from `s3://` and `az … -fci/x` are writes too.
- A write outside the project whose result can differ between runs with the same hash makes the job always run (#564).
  That's a download into a file or folder outside it (`curl -o ~/.npmrc URL`, `wget -P /usr/local/bin URL`,
  `gh release download -D ~/.local/bin`, `git clone URL /opt/x`), an in-place edit of a file there (`sed -i … /etc/…`,
  `xxd -r`), text cigen can't see written into `/etc/hosts` (`echo "$ip db" | sudo tee -a /etc/hosts`), and a file
  `touch`, `mkdir`, `rm`, `chmod` or `chown` changes at a path built from a value cigen can't see (`touch "$OUT"`, a
  glob outside the project). So is an assignment before a program that may name where it writes, built from such a
  value (`DESTDIR=$X make install`, `PIP_TARGET=$X pip install x`): a name holding `DIR`, `PATH`, `ROOT`, `PREFIX`,
  `TARGET`, `DEST`, `HOME`, `BIN` or the like, or a value holding a `/`. These skipped before. A literal one does the
  same on every run, so it still skips. `$HOME`, `$RUNNER_TEMP`, `$RUNNER_TOOL_CACHE`, `$TMPDIR`, `$CARGO_HOME`,
  `$PWD` and `$(mktemp -d)` are values cigen sees, as is a variable the step's leading assignments set to one
  (`T=$RUNNER_TEMP/x; rm -rf "$T"`). In a container job, `/__w/_temp` (the runner's temporary directory there) counts
  as a temporary directory.
- A log, report or data file outside the project counts as a harmless write only directly in the home directory
  (`~/test.log`), as the docs say. One deeper or elsewhere (`/usr/local/share/x/list.txt`,
  `~/.local/lib/…/entry_points.txt`, which Python reads unnamed) makes the job always run.
- Text from a committed file written into `/etc/hosts` (`cat ci/hosts | sudo tee -a /etc/hosts`) leaves the job
  skipping only when every file is one the job's hash reads and nothing earlier in the job may have written into the
  project where cigen can't tell what: an action, a module's step, or a command it doesn't model (`aws s3 sync`,
  `gh run download -D ci`). Otherwise the job always runs.
- Any writer into `/etc/hosts` or apt's pin priorities passes the same check, not only a redirection or `tee`: a
  download (`curl -o /etc/hosts URL`, `aws s3 cp … /etc/hosts`), a remote copy, a link, a move, an in-place edit or a
  copy from outside the project makes the job always run. These skipped before. A `cp` or `install` of committed
  project files leaves it skipping, as `cat` of them does.
- `validate` and `generate` note a job that pins `actions/upload-artifact` to a commit cigen's list of its releases
  doesn't hold, such as a newer release a Renovate bump brings in. cigen reads such a commit as a release before v4, so a
  job that downloads the artifact may always run. The note says to update cigen or pin a tag, and `--strict` doesn't
  fail on it.
- An action's owner and repository, and its `with:` input names, are now read in any case, as GitHub reads them
  (#668). `Build-Contexts:` on `Docker/Build-Push-Action` used to be missed, so the job hashed without the extra
  context and skipped after an edit there. The same holds for `pnpm/action-setup`'s `run_install`,
  `download-artifact`'s and `upload-artifact`'s inputs, cache paths, a checkout's `ref` and the setup actions that
  decide which toolchains a job hashes. One input set twice in two cases makes the job always run.
- A step's `working-directory`, or an action's `working_directory` input, that holds a command's parameter
  (`<< parameters.dir >>`) is placed with each value the calls pass, and the step is read from each directory (#695).
  Before, the template itself was taken as the directory, which cigen can't place, and the job never skipped. Immich's
  CI passes its mise action a directory this way.
- Toolchain pins (`mise.toml`, `.tool-versions`, `.nvmrc` and the rest) in a directory a step runs in, or between it
  and the root, are in the job's hash, as the root's are (#701). That covers a step's `working-directory`, an action's
  `working_directory` input, `defaults.run.working-directory` and each directory a script's `cd` reaches. Before, only the root's counted, so a job whose mise
  action ran in `mobile` skipped when `mobile/mise.toml` pinned a new version.
- A download to a path above the workspace root (`curl -o "$GITHUB_WORKSPACE/../.npmrc" URL`, or the same with
  `${{ github.workspace }}/..`) makes the job always run, as a download to `../.npmrc` does. So does an action input
  whose default is such a path. Before, the job could skip after what the URL served changed (#731).
- `git submodule foreach` counts its command as leaving the submodules at their pins only when it's a git subcommand
  known to: `status`, `fetch`, `clean`, `reflog`, `repack`, `prune`, `tag -l` and the like, a `branch` without `-f`,
  `-m` or `-c`, or a `checkout`, `reset` or `restore` with no ref. Any other command makes the job always run, such as
  `git cherry-pick`, `git branch -f`, `git update-ref`, `git checkout origin/main -- .` or `git lfs migrate`, and so
  does a list joined by a lone `&`.
- A write target with `..` is read from where the command runs, its step's `working-directory` and any `cd` included
  (#551): `cp app ../build/app` from `server/` writes in the project, and no longer makes the job always run. A
  symbolic link's text is read from the link's own directory, as the system reads it:
  `ln -s ../build/models data/models` links inside the project, and `ln -s ../x models` from the root still makes the
  job always run.
- A folder a download or copy filled under a temporary directory counts as what it wrote (#621). After
  `curl -o "$RUNNER_TEMP/dl/x.sh" …`, a later step's `tools/check.sh "$RUNNER_TEMP/dl"` (or `/tmp/dl`, or a path under
  it, the temporary directory itself, a spelling with `//` or `.` parts, `-I/tmp/dl`, or a local composite action's
  `run:` naming it) let the script run the download while the job skipped. The job now always runs.
- The same holds for a download into the project (#635): after `curl -o dl/x.sh …`, a later word naming `dl`
  (`./dl/`, `"$GITHUB_WORKSPACE/dl"`) or the project's root (`.`) makes the job always run. Folders are compared
  ignoring case and with `/private/tmp` read as `/tmp`, as on a macOS runner; a `..` under the temporary directory
  counts; and `${{ runner.temp }}` or `${{ github.workspace }}` in a local composite action's `run:` names the
  directory.
- Any write into the project counts the same way, not only a download (`cp`, `scp`, `rsync`, `install`, `mv`,
  `dd of=`, `cat x > dl/x.sh`), and so do a short option's attached value (`perl -Idl`, `-Ddl`) and the runner's own
  paths (`/home/runner/work/_temp/dl`). After a write whose content cigen can't see (a download, a copy from another
  host or from outside the project), the folders above the written one (`tools` after `curl -o tools/dl/x.sh`) and
  the project's root, however it's spelled (`./.`, `.//`), count too. A copy of a project file or a command's output
  in a file doesn't make `npx eslint .` always run.
  In a local composite action, any expression mentioning the temporary directory or the workspace
  (`${{ format('{0}/dl', runner.temp) }}`), and a `with:` value naming a written folder or file, make the job always
  run too.
  The same holds for a redirect of a program that reads the network, a container or a git revision other than the
  commit being tested (`gh api … > dl/x.sh`, `git show origin/main:x.sh > …`, `git show HEAD~1:x > …`, but not
  `git rev-parse HEAD > sha.txt`), of a command whose words hold a variable or an expression (`echo "$SCRIPT" > …`),
  or of a pipe from one.
- A variable a step set to plain text earlier is read as that text where the step uses it later. After `FLAGS=""` on
  its own line, `rspec $FLAGS spec/models` is no longer refused as a value cigen can't see. The assignment must stand
  alone at the top level, outside any `if`, loop, group or function, and nothing else in the step may change it.

### Commands

- An `--after` or `--restores` edge that `cigen plan --circleci-continue` can't use names its flag, and says when a
  job doesn't exist.
- `cigen plan --circleci-continue` takes `--restores <job>=<need>`, as `--github-decide` does: a passed need whose
  `artifacts:` a running job restores may leave the pipeline. CircleCI's generated config doesn't pass it yet.
- `cigen validate` reads git's listings and each step file's environment-file facts once for all jobs instead of once
  per job, so a large project validates several times faster (mastodon: 19 s to 3 s).
- `cigen validate` warns once for the files a job derives that one exclude covers, naming the first two and counting the
  rest, instead of once per file. A project with a workspace's `package.json` under an exclude got hundreds of lines.
- `cigen hash --export-env github|bash` gives the job's steps its named command outputs through `$GITHUB_ENV` or
  `$BASH_ENV`, and `cigen replay --assume-fixed-commands` treats command outputs as never changing (by default a job
  with a command input runs on every replayed commit).
- `cigen generate` and `cigen validate` give an error (`refused_step`) for each step or job key cigen refuses under
  `strict_inputs` with no `trust_inputs`, located at the step (`commands.<name>.steps.<i>` for a command's step), with
  the line to paste and the hint for a spelling cigen reads. They warn about each step set aside (`step_set_aside`;
  `validate --strict` doesn't fail on it) and each `trust_inputs` that covers nothing (`trust_inputs_unneeded`). The
  `vouched_step` warning is gone.
- `cigen generate` prints ``note: job `<id>` runs every time: <reason>`` for each job that runs every time by design
  (no `inputs`, `always_run`, a need that always runs), so none does so without saying why. Each such note, and each
  "always runs" warning, prints once.
- A job that runs every time because a job it needs does names that job and why, in `cigen generate`'s note,
  `cigen validate`'s `job_never_skips` warning and `cigen plan`: for a need with a step cigen refuses (one that sets
  `always_run`), the step and where it is (#614). `validate` no longer warns a second time about a job that sets
  `always_run`.
- `cigen explain` lists "Trusted steps", "Steps set aside" and "Refused" in place of "Vouched steps", each with a
  `refused:` line per reason; its JSON has `derived.refusals` (`origin`, `why`, `handling`) in place of
  `derived.vouched`.
- `cigen replay`'s JSON has `trusted` in place of `vouched`, and `totals.trusted_steps` and `trusted_jobs` in place of
  `vouched_steps` and `vouched_jobs`, counting trusted and set-aside steps.
- `cigen generate`, `cigen plan` and `cigen explain` are much faster on a large Maven project. The `java` module parsed
  every pom again for each job that listed it, and each pom's parents again for every module below them. A local
  `cigen plan` also asked git about every pom once per job. On Keycloak (183 poms, 72 jobs), generate went from 148 to
  40 seconds, plan from over 30 minutes to 49 seconds, and explaining one job from 199 to 13 seconds.
- `cigen generate` no longer slows down as a job's run steps get longer (#703). It used to run `git` twice for each
  word of a step's command, so 96 jobs with 1,600-character commands took 75 seconds in a debug build. Those lookups
  now read each repository's listing once, and the same config takes about 4 seconds. A test now fails if generate runs
  git more often for long steps than for short ones.
- `cigen hash`, `validate`, `plan` and `replay` list each directory of task files (`lib/tasks`, `rakelib`) once, rather
  than once per step that runs `rake`. On a project with a large index and many `rake` steps (Discourse), those listings
  were most of cigen's git calls, and a replay paid them again on every commit.
- `cigen hash --skip-actions <digest>` checks cigen's skip actions against the digest the workflow was generated with
  and adds it to the hash. `cigen plan` shows the hash such a job computes in CI, and `cigen explain` says the digest is
  added there.
- `workflow_too_large` and the `workflow_size` warning say how many bytes the skip machinery takes in the workflow, and
  what to do: split its jobs by groups that don't need each other, shrink a matrix, or set `always_run: true` on jobs
  not worth skipping.
- `cigen-store-conformance` (in `crates/passstore-conformance`, built from source) checks a pass store against cigen's
  HTTP protocol from outside, so another store can be held to the reference store's behaviour. It runs the protocol's
  cases over HTTP with a command you give it that mints tokens and one that registers repositories. Its tokens carry a
  40-hex `sha`, as GitHub's ID tokens do.

### Config

- `cigen generate` and `cigen validate` warn about an `after_all` job with nothing left to wait for, and about
  `gates: false` in a workflow with no `after_all` job. When an `after` check fails on a job `after_all` added, the
  error says so and suggests `gates: false` or `after_all: true` on that job.
- A job with `after_all: true` waits for every other job in its workflow, as if each were in its `after`. Use it for a
  deploy, an approval or a "pipeline passed" notice that should wait for the whole of CI. Other `after_all` jobs,
  CircleCI approvals and jobs that wait for this one are left out, and `gates: false` leaves out a job that only
  reports. A job the plan skips drops out of the wait, as from any `after`. `cigen explain` marks the jobs it added.
- `cigen validate` refuses two jobs whose `artifacts:` overlap when one job needs both. The second job's outputs would
  replace the first's files in that job's checkout.
- A boolean key in a `github:` block, such as the `true:` that YAML 1.1 tools like PyYAML write for GitHub's `on:`, is
  an error (`boolean_github_key`) that names the key and says to write `on:`. Before, cigen passed the key through and
  gave the workflow its default triggers (#788).
- A `.star` file's evaluation may hold 128 MiB, and no single step may take the evaluator past 256 MiB (#656):
  `"x" * 1000000000` and the like fail with a `starlark_error` at the file and line, never a crash; so does a
  `repo.read` of a file over about 120 MiB. Values nested as deep as the tick budget allows print without overflowing
  the evaluator's stack, and a panic in the evaluator is reported as a `starlark_error`, not as an evaluator that
  stopped answering.
- Starlark files in `.cigen/` build config at generate time (#648): every top-level `.cigen/*.star` file can loop,
  call helpers it `load()`s from `.cigen/`, and register jobs, commands, templates and workflow settings with
  `cigen.job`, `cigen.command`, `cigen.template` and `cigen.workflow`. `repo.read`, `repo.exists` and `repo.glob` see
  the files git tracks, and `yaml.decode` reads YAML as config files are read. What a `.star` registers is ordinary
  config, hashed like any other; a job, command or template defined both there and in YAML, or twice, is an error.
  YAML stays data. `cigen explain` names the `.star` line that built a job and the files the `.star` files look at.
  The evaluator is `cigen-starlark`, a second program in the release archives and the Docker image, which
  `install.sh` and the generated install steps install beside `cigen`. New error code: `starlark_error`.
- A job's own image can come from a private registry: `image: { name: <image>, credentials: { username, password } }`,
  or `image: { built_by: <job>, credentials }` for an image built in the workflow. CircleCI gets the login as the
  image's `auth`, GitHub Actions as the container's `credentials`. The password must name a secret, and the login
  stays out of the job's hash, so adding or rotating one reruns nothing.
- `trust_inputs: "<reason>"` beside a `run:` or `uses:` step's own keys trusts a step cigen refuses, in a job or a
  command: a script the strict grammar can't read, a local action it can't place, a directory it can't place. Like an
  `unsafe` block in Rust, it skips cigen's checker for that step, and the config takes responsibility that the step's
  effects are covered by the job's inputs. The reason and the step are in the job's hash. It's an error on a step that
  calls a command, a cache step or a `- modules:` step.
- `strict_inputs: false`, at the top of the config, on a workflow or on a job (the most specific wins), sets refused
  steps aside with a warning rather than failing.
- A job's `trust_inputs:` mapping trusts a refusal from one of the job's own keys, such as a variable an `env:` sets for
  the whole job: `trust_inputs: { env.HOME: "<reason>" }`. It takes `env.<NAME>`, `defaults.run.working-directory` and
  `defaults.run.shell`, and covers that key only.
- A `java` module (`modules: [java]`) installs a JDK with `actions/setup-java` and caches Maven's local repository and
  the Maven wrapper's download, on GitHub Actions and CircleCI. The version comes from `.java-version`,
  `.tool-versions` or `.sdkmanrc`, and files that disagree are an error naming each one. A loose Temurin version
  (`21`) resolves to the newest release it takes in, so a new release reruns the job.
- The `java` module leaves each of the project's own artifacts (`groupId:artifactId`) out of the cached repository.
  cigen reads them from the root pom and its modules, so a sibling module's old SNAPSHOT never stands in for the
  commit's. A dependency that shares the project's groupId stays cached. `exclude_groups` leaves out whole groups. A
  groupId or artifactId from a property is read when a pom in the project defines the property. Otherwise it's an
  error rather than a guess. Third-party SNAPSHOTs and Maven's download markers never go into the cache.
- Every `pom.xml`, the parent poms above `path`, `.mvn/**` in `path` and the folders above it, a settings file
  `.mvn/maven.config` names, `mvnw` and the version files are the module's inputs, so a changed pom reruns the job.
- The node module reads Node's version from a `nodejs` (or `node`) line in `.tool-versions` as well as `.nvmrc` and
  `.node-version` (#594). asdf and mise take the first version on the line, and so does cigen; a `.tool-versions`
  without that line doesn't pin Node. Version files that agree are all hashed, so an edit to any of them reruns the
  job, and files that disagree are an error naming each file and its version. Before, a Node pinned only in
  `.tool-versions` needed `version:` and the file listed in `inputs` by hand. A job whose `.tool-versions` pins Node
  hashes differently once after upgrading.
- The node module accepts `version:` beside Node's version files (`.nvmrc`, `.node-version`, a `nodejs` line in
  `.tool-versions`) when every file names the same version, a leading `v` aside and nothing looser (`22` doesn't match
  `22.11.0`). Every such file is hashed, so an edit to one reruns the job. A mismatch is an error naming each file, its
  version and `version:`'s. Before, any version file beside `version:` was an error. `version: preinstalled` ignores
  them, as before.
- The node module accepts Yarn 1 without `packageManager` in `package.json` when `yarn.lock` is a Yarn 1 lockfile
  (`# yarn lockfile v1`) and `.tool-versions` pins an exact Yarn 1 release (`yarn 1.22.22`). Corepack installs that
  release, the install is `yarn install --frozen-lockfile`, and `.tool-versions` is an input, so a new Yarn reruns the
  job. Without a pinned Yarn, the module refuses and names both ways to pin it, since the runner's own Yarn could change
  while the hash stays the same. A Yarn 2 or later lockfile without `packageManager` is refused as before. So is
  anything else that would make Corepack run another release: a `packageManager` in a `package.json` above the
  package, a `devEngines.packageManager` that doesn't name `yarn` at exactly the pinned release, and a `.corepack.env`
  in the package, above it or tracked under it.
- For a Yarn project, the release an rc file names (`yarn-path` in `.yarnrc`, `yarnPath` in `.yarnrc.yml`, which Yarn 1
  reads too) is an input, so a new release there reruns the job. The rc file must be tracked, the path must stay in
  the project with every symbolic link on its way followed, and the file it leads to must be tracked; anything else is
  an error. Before, `yarnPath` was hashed only as written, and `yarn-path` not at all.
- A `.tool-versions` Node or Yarn version that isn't a release (`system`, `ref:…`, `path:…`) is an error naming the
  file and line.
- The ruby module accepts `.ruby-version` and `.tool-versions` side by side when they name the same Ruby (a `ruby-`
  prefix aside), and hashes both, so a change to either reruns the job (#593). Two that disagree fail with a message
  naming both files and versions and the `ruby` line to change. Before, any two were refused.
- The ruby module accepts `version:` beside `.ruby-version` and `.tool-versions` when they all name the same Ruby (a
  `ruby-` prefix aside, nothing looser: `4.0` doesn't match `4.0.10`), and hashes every file. A mismatch fails naming
  `version:`'s value and each file's. Before, `version:` with any version file was refused.
- `cigen validate` refuses a job's `github: { needs }` that names a job cigen adds (`cigen_gate_<workflow>`,
  `cigen_plan`, `cigen_install`) (#578). The block is passed through, and the gate needs every job, so `generate` wrote
  a cycle and GitHub refused the whole workflow file. The error names the job and says to require the gate in branch
  protection instead.
- A workflow's `planner: { gate_name }` names the check its gate reports under (GitHub's job `name:`), such as the
  required check it replaces, so branch protection needs no change when a project adopts `skip: planner`. The job's id
  stays `cigen_gate`. A required check matches by name in every workflow, ignoring case, so `cigen validate` refuses
  (`invalid_gate_name`) one at the top level, an expression, one with spaces at an end or invisible characters (control, zero-width and bidirectional characters, no-break spaces), one
  starting with `cigen_`, one two workflows share, and one any job of any workflow can report a check under: its
  generated id, its `name:` (`${{ }}` matching anything, a number as GitHub writes it), its GitHub matrix's `<name> (…)` checks or its stand-in's
  `<name> (skipped)`.
- A `planner:` key with no value (`runs_on:`, `checkout: null`) is refused rather than read as the default.
- The `python` module takes uv's `all_packages`, `all_extras` and `only_groups`, which add `--all-packages`,
  `--all-extras` and `--only-group` to its `uv sync`. Turning one on reruns the job (#784).
- The `python` module installs free-threaded builds (`3.14t`), PyPy (`pypy3.11`) and versions with only prereleases
  (`3.15`). Each floats on its own releases, PyPy's from PyPy's release list. A cigen `matrix:` job can give each
  instance its own Python with `version: '${{ matrix.python }}'` (#783).
- A step cigen passes to the provider as written (a command call, a `when:`, a `uses:` step's inputs) keeps the final
  newline of a block scalar (`|`) at its end (#772). Before, the value reached the generated config one character
  short, which changed a here-doc body or file contents passed as a parameter.
- A `run:` or `uses:` step inside a CircleCI `when:` or `unless:` takes `trust_inputs` (#768), as a step at the top of
  a job's or a command's steps does. Each step inside is read as a step of its own, so the trust covers that step
  alone, and the key never reaches the provider. Before, the key there was refused, which left `strict_inputs: false`
  as the only way to keep such a command's jobs skipping. `trust_inputs` anywhere else inside a `when:` is still an
  error.
- `cigen validate` and `cigen generate` refuse a step that calls a command no one defines (`unknown_command`, #763).
  The error names the command, the job or command whose step calls it, and the file. Before, `validate` passed such a
  config, and `generate` failed inside the CircleCI provider with CircleCI's own message and no file. CircleCI's own
  steps, orb commands (`orb/command`) and names a parameter fills in aren't looked up, and the steps inside a `when:` or
  `unless:` are checked too. A call
  to a command that fails to parse isn't reported too: the command's own error is the one to fix (#767).
- A job's `when_skipped:` lists steps that run in its place when it skips, for a service that expects a report from the
  job on every commit (GitHub Actions only). Under the planner they run in a job of their own, `cigen_skipped_<job>`,
  with the job's runner, environment, secrets, matrix and own `if`, which the gate needs: a stand-in that fails fails the gate. Under
  `skip: in_job` the job runs them itself. `checkout: true` checks the repository out first. The steps aren't in the
  job's hash, and the stand-in never records a pass. `cigen validate` refuses one that can never run or that reads
  what the skipped job makes (`invalid_when_skipped`), and one in a config that generates for CircleCI.

### GitHub Actions

- `cigen validate` warns when a job with service containers (its own, the `services` module's or its `github:`
  block's) uses a step that restarts Docker (#704). That's `lockyer-labs/github-actions-hacks` with its `docker` input
  `true` or unset, or its `/docker` sub-action, in the job's steps or a command's (named in the warning). Restarting
  Docker on a GitHub-hosted runner stops the services, and nothing starts them again. The `services` module's docs
  say so too.
- The workflows cigen generates pass actionlint with ShellCheck, and zizmor's `template-injection` check, even under its
  `pedantic` persona. A value from a GitHub expression now reaches a generated `run:` script through the step's `env:`
  or a variable the runner sets, never pasted into the script: in the planner's plan step, the services module's
  "Connect to the job's services" step, the Playwright module's prune step, and the S3 pass store's repository id
  (`$GITHUB_REPOSITORY_ID`). The services and Ruby modules write `$GITHUB_ENV` and `$GITHUB_OUTPUT` in one group each, and a plan
  reason that names a key is quoted so ShellCheck doesn't read it as a command. The services, Ruby, Go and Playwright
  modules' steps change, so each job that uses one runs once.
- Released actionlint (1.7.12) still reports a service container's `command` as an unknown key, though GitHub runs it.
  The docs say how to ignore that one error until an actionlint release includes its fix.
- `local_clone:` expects skipped files (skip-worktree) only in a job whose `checkout:` has `sparse-checkout`. A sparse
  setting an earlier job left in the workspace no longer lets Verify pass a file git doesn't read.
- `local_clone:` keeps a bare mirror of the repository on self-hosted runners, and each job's checkout borrows its
  objects, so it fetches only what the mirror lacks. A step before the checkout updates the mirror under a lock with
  a timeout, and gives up without failing the job when anything goes wrong. A step after it fails the job unless the
  checkout is exactly the commit under test, re-hashing the commit and every file, since a job on the runner could
  rewrite the mirror's objects. It runs on Linux only, skips pull requests from forks, and is refused on
  `pull_request_target` workflows and on jobs checking out another `ref` or `repository`. The setting isn't in any
  job's hash. See [local clone](https://cigen.dev/docs/local-clone/).
- The `java` module's clean-up, which lists one folder per reactor pom, runs from one generated script under
  `.github/cigen/steps/` once the list is longer than the step that runs the script (about a dozen modules). A new
  module makes a new script, and the job reruns. Smaller reactors, jobs on Windows, and jobs with a `checkout:` that
  may leave cigen's files out run it inline.
- A job that takes a skipped producer's outputs unpacks and checks them with `.github/cigen/outputs-unpack.bash`, and a
  producer packs them with `outputs-pack.bash`. Each step is a few lines in the workflow instead of the whole script.
- Each step that runs one of these scripts checks its SHA-256 first. A script that is missing or was edited by hand
  fails the step, and so does a runner with neither `sha256sum` nor `shasum`. Every generated script stops at its first
  failing command.
- A job whose `checkout:` sets `github-server-url`, or an option cigen doesn't know, runs cigen's scripts inline, since
  its checkout may not hold this commit's `.github/cigen/`.
- The kache module's `remote` takes `write_access_key_secret` and `write_secret_key_secret`, for write keys stored in the
  write environment under names of their own (such as `KACHE_RW_ACCESS_KEY_ID` beside a read-only repository secret
  `KACHE_RO_ACCESS_KEY_ID`). Each key goes to kache-action as one expression,
  `${{ secrets.<write name> || secrets.<read name> }}`, so only a push to `save_branch`, the one job that names the
  environment, gets the write keys. Set both or neither; a write name equal to its read name, one with
  `write_environment: null`, and either on CircleCI are errors. Store the write secrets only in the environment, never
  as repository secrets. The names are in the job's hash.
- A job that unpacks a producer's `artifacts:` now fails when the tar was cut short. tar unpacks a tar cut at a file
  boundary without an error, so the job could run with part of the outputs. The producer's tar now ends with a list of
  what it packed, and the job checks that list before unpacking anything.
- `runner_speedups:` restarts Docker after a job's skip check, in a step of its own ("Speed up Docker"), so a job that
  skips no longer pays for the restart (0.5 s on x64, 2.5 to 3 s on arm64).
- cigen speeds up GitHub-hosted Linux runners in each job's first step, before the checkout: `/` is remounted
  without online discard, git checks out with one worker per CPU, and `apt-get update` skips translations, package
  list diffs, AppStream metadata and the `command-not-found` index. A job whose steps use Docker, and that has no
  `services:`, also restarts Docker with overlay `metacopy`, and `docker_ram_disk` moves Docker's data to a RAM disk.
  `runner_speedups: false`, or a mapping such as `{ apt: false }`, turns them off at the top level, on a workflow or
  on a job. The settings aren't in any job's hash. The ideas come from lockyer-labs/github-actions-hacks (MIT). See
  [runner speedups](https://cigen.dev/docs/runner-speedups/).
- The `services` module starts each server on GitHub with its durability settings as the service container's
  `command`, as it already did on CircleCI. The health check used to change them at run time once the server was
  ready. Now InnoDB's doublewrite buffer is off on GitHub too, and a random or hashed MySQL root password
  (`MYSQL_RANDOM_ROOT_PASSWORD`, `MARIADB_RANDOM_ROOT_PASSWORD`, `MARIADB_ROOT_PASSWORD_HASH`) is no longer an error.
  The module's services change again after 0.4.0's, so each job that uses it runs once more on GitHub, and on CircleCI
  too in a config that generates for both providers (a module's hash covers its expansion for every provider the config generates).
- A job checks the files under `.github/cigen/` that it runs in one step, right after the checkout. The step lists
  each file's SHA-256 for `sha256sum -c` (or `shasum -a 256 -c`), which names a missing or hand-edited file and fails
  the job before any of the files runs. This replaces the check each step carried before its script. `skip-end` is
  left out, because `skip-start` compares both skip actions with the workflow's digest before `skip-end` runs.
- `skip-start` checks `.github/cigen/install.sh` before it runs it, so a hand-edited install script fails a job that
  would otherwise skip. A planned job that never looks up its own pass leaves `install.sh` to the plan job's check.
- The gate records no pass when `cigen_plan` failed. Every job ran in that run, so the cost is a rerun next time.
- On a GitHub runner, outside a container, the `java` module's steps run through two local actions that
  `cigen generate` writes, `.github/cigen/java-restore` and `.github/cigen/java-save`. A job carries one step for each
  rather than eight. The actions' digest is in each job's hash, so a cigen release that changes them reruns the jobs
  that use them. A container job carries the steps inline, as before.
- Jobs on Windows run cigen's scripts from `.github/cigen/` like any other job, the `java` module's clean-up included,
  rather than carrying them inline. The folder's `.gitattributes` holds them LF whatever `core.autocrlf` says, so each
  step's SHA-256 check passes with Git Bash's `sha256sum`.
- The planner's gate records every planned job in one step, then saves each pass, rather than writing a record step per
  job. It reads the jobs' results from one variable and their plans from one planner output.
- The `java` module writes its save condition once per job, on its first step, and every save reads that step's output.
  Each save takes its key from its restore: the key the restore looked up, not one computed again after the build,
  which differs when a build rewrites a pom.
- The planner hands a job the Rust manifests it resolved only when the job, or one it needs, uses the rust module.
  Other planned jobs no longer carry an empty `rust_channels_<job>` output and variable.
- The plan job's outputs for each planned job are named by the job's place in the plan (`plan_0`, `hash_0`, `queued_0`
  and the rest) rather than by its id, so a long job id no longer costs bytes on every line that reads them. Error and
  warning text still names the job.
- On a GitHub runner, outside a container, a job gets each producer's outputs with one step that uses a local action,
  `.github/cigen/outputs-get`, in place of the four steps it carried before. A job in a container, or one whose
  checkout may move cigen's files, carries the steps inline as before.
- A simple `skip: planner` job takes about 2,850 bytes of the workflow, down from 2,920, and about 3,040 under a merge
  queue, down from 3,130.
- A `when_skipped` stand-in's steps get `CIGEN_SKIPPED_HASH`, the job's hash, and `CIGEN_SKIPPED_PASSED_SHA`, the
  commit whose run passed at that hash: from the pass store's record, the Actions cache's pass marker, or this commit
  after a merge group. It's empty when unknown, never a guess. Pass markers now hold the commit beside the date; a
  marker from an earlier cigen still skips the job as before, with the commit empty.
- A stand-in whose job's `env:` is one expression (`${{ fromJSON(...) }}`) now gets `CIGEN_SKIPPED_HASH` and
  `CIGEN_SKIPPED_PASSED_SHA` on each of its steps, where both were left out. `cigen generate` refuses a stand-in step
  whose own `env:` is one expression, saying to write it as a mapping.
- The `rust` module installs cargo tools on GitHub Actions with `tools:` (`tools: [cargo-hack, cargo-deny@0.18]`),
  through `taiki-e/install-action` pinned to a commit (#804). A tool with an exact version installs that version. A
  tool with no version, or a line such as `0.18`, installs the newest stable release it takes in. Each tool's
  release is in the job's hash, so a new release or a changed pin reruns the job.

### CircleCI

- The sparse checkout's warning about a missing `$CHECKOUT_KEY` now appears only when the job's SSH agent holds no key
  either. CircleCI may load the checkout key into the agent, and then the checkout works.
- A job's `checkout: { fetch-depth }` sets that job's checkout, as on GitHub. `fetch-depth: 0` is CircleCI's full
  `checkout` under a shallow project checkout, and a number above 0 fetches that many commits. Before, CircleCI jobs
  ignored the setting (#790).
- A job with `artifacts:` hands its outputs to the jobs that need it. After its own steps it checks and packs them,
  and passes them on through the workspace. When it records its pass, it also saves them in a cache entry of their
  own, just before the pass. A job that needs it unpacks the outputs after its checkout, and fails if one is missing.
  Both jobs must run in a Docker image on CircleCI's cloud, with bash and GNU tar. A step checks for both and names
  the fix. `cigen generate` warns (`CIRCLECI_ARTIFACTS_HANDED_TO_NO_JOB`) about a job that can't take part. Restoring
  the outputs when the plan skips the producer comes next.
- A job with `artifacts:` can now skip on its pass while a job that needs it runs. The job that needs it restores the
  outputs from the entry saved beside that pass, from its own branch or the default branch. If the entry has expired,
  the job fails and names the fix: rerun with the pipeline parameter `skip_cache` set to `true`, or push a commit with
  a commit flag whose effect is `rerun`.
- `planner: { checkout: sparse }` makes the setup job's checkout sparse and blobless: the config's folder, `.cigen/`
  and `.circleci/` with the root's files. In place of CircleCI's built-in checkout, the setup job writes the published
  SSH host keys of github.com, bitbucket.org and gitlab.com and the project's checkout key (`$CHECKOUT_KEY`). cigen
  reads every other file it hashes from git, fetching its blob with that key, so the hashes match a full checkout's.
  Every other job checks out in full. `runs_on` and a workflow's own `planner:` are refused on a CircleCI-only config,
  and with both providers a workflow's planner can't set a `checkout:` other than the top-level one.
- A blob fetch that fails on CircleCI explains how to check the project's checkout key.
- The setup workflow now uses `circleci/continuation@2.0.2` (was 1.0.0). It retries the continue request up to five
  times on a refused connection, a timeout or a transient error from CircleCI's API, so a brief outage no longer fails
  the pipeline.
- A pipeline triggered with a pipeline parameter other than its default (from the API or the "Trigger Pipeline" button)
  failed in the setup job with `{"message":"Conflicting pipeline parameters."}`, and none of its jobs ran.
  The setup job no longer passes the trigger's parameters to the continued pipeline: CircleCI passes them on itself.
- A commit flag can take a `parameter:`, a boolean pipeline parameter cigen declares. A pipeline started with it
  `true` sets the flag, a scheduled pipeline included, so a second schedule that passes `weekly: true` can run the jobs
  waiting for `weekly`. A flag needs a `subject`, a `parameter` or both.
- A job can run in an image another job of the workflow builds: the build job names its image with
  `image_output: { name, tag }`, and the job sets `image: { built_by: <job> }`. The tag is made of `{hash}`, the build
  job's hash, `{arch}` and `{NAME}`, the output of the build job's command input named `NAME`, so a project's own tag
  script works unchanged. The setup job fills each tag in before continuing, and a change to a parent image's build
  reruns its children and the jobs that run in them.
- A job that runs in an image a flag-gated job builds (`image: { built_by }` on a build job with `run_if_flag`) must
  wait for the same flags. `cigen generate` refuses it otherwise, since with the build left out after a change, nothing
  would push the tag the job pulls.
- A matrix can give some of its instances settings of their own with `settings:`. Each entry's `for` picks instances,
  as an `exclude` entry does. Its `run_if_flag` makes those instances wait for a commit flag, and its `circleci:` keys
  go over the job's own, so an `arm64` instance can run weekly on an Arm resource class. Each instance keeps its name and
  hash either way. A job that needs a gated instance must wait for its flags, checked instance by instance. A `${{ matrix.<key> }}` in an entry's `circleci:` value gets each
  instance's value, and an entry that matches only combinations `exclude` removes is an error.
- A job that unpacks a producer's `artifacts:` now fails when the tar was cut short, as on GitHub Actions.
- The `rust` module's CircleCI cache holds what the Cargo book says to cache: from `~/.cargo`, only the registry index,
  the downloaded crates and git's databases. `target/` is pruned before the save, so it holds only the dependencies'
  builds: the workspace crates (`cargo clean --workspace`) and the incremental state go. It no longer grows with every
  save. The job's steps run with `CARGO_INCREMENTAL=0` unless the job sets it, as on GitHub. The key starts
  `cargo-v2-`, so the first run after upgrading misses once.

### Known limits

- A remote composite action's steps aren't read: it's hashed by its commit alone.
- The node module can't see the Yarn rc files, `package.json` files and `.corepack.env` that Yarn and Corepack read
  above the checkout (the home folder, `/etc`, a runner's work folder). A hosted runner's fresh checkout has none; a
  self-hosted runner's can.
- An exact version's own dependencies resolve when the runner fetches it, so a new release of one can change what the
  job runs at the same hash.

### Docs

- The homepage, README and roadmap list shallow checkouts and the local clone for self-hosted GitHub runners as built,
  and the README describes `cigen analyze` as built.
- The HTTP pass store section names VisualCI's free hosted store (`url: https://api.visualci.com/cigen`) for GitHub
  Actions, with what a pass holds, its limits and when a pass is deleted. The homepage, overview and roadmap list it as
  built.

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
