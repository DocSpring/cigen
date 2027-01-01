---
title: How skipping works
description: How a job's hash becomes a skip on GitHub Actions, the rules it follows, and its limits today.
---

Skipping rests on one rule: **a job may skip only when everything its result depends on is exactly what it was when it
last passed.** cigen hashes that state (the job's [inputs](/docs/inputs/), declared and derived), and keeps a record of
each hash that passed.

## On GitHub Actions

Every job with `inputs` gets cigen [installed on the runner](#installing-cigen-on-the-runner), then four steps after
its checkout. The exception runs on every commit: the `cigen_install` job, which builds cigen. Each instance of a
[`matrix:` job](/docs/jobs/#matrix) skips on its own, with its entry in its hash. A job that needs a matrix job
hashes each of its instances, so it reruns when any one of them does. The steps:

1. **Compute source hash.** `cigen hash --job <id>` hashes the job's inputs and writes the result to a step output.
   `<id>` is the job's id in the config: a job in `jobs/build/test.yml` is generated as `test` (or `build_test` with
   `stage_prefix`), and hashed as `build/test`. cigen keeps its state out of the checkout, so a step that walks it
   (a formatter, `git status --porcelain --ignored`, an untracked-files check) never sees it: pass markers under
   `~/.cache/cigen/skip-cache/<job>`, and its file-hash cache and the cigen an install job builds under
   `$RUNNER_TEMP/cigen/`, which the runner empties every job (from 0.3.0). 0.2.2 and earlier keep them in the checkout,
   under `.cigen/cache/` and `.cigen/skip-cache/`. The marker path is written with `~` because
   actions/cache's version includes the path exactly as written, and a container job sees `runner.temp` as another
   path than the planner does; `~` is one string, and each side expands it to its own home. On a self-hosted runner,
   whose home persists, a marker left by another run or repository can't skip a job: only the cache key decides, and
   the record step empties the job's marker directory before it writes. A home cigen can't write (a container that
   runs as a user who doesn't own `/github/home`) warns and records nothing, so the job stays green and runs next
   time.
2. **Restore skip cache.** `actions/cache/restore` looks for the exact key `job-skip-<os>-<arch>-<job>-<hash>`. The
   `<arch>` part is new in 0.3.0: 0.2.2's key leaves it out. Only an exact match counts.
3. **Skip job (cached).** On a hit, every remaining step is skipped and the job ends green. A
   [scheduled run](#scheduled-runs) never skips.
4. **Record job completion** and **Save skip cache.** If every step passed, a marker is saved under that key
   (`actions/cache/save`), so the next run with the same hash skips. From 0.2.1, only runs that
   test their own branch's code record: `push`, `pull_request`, `merge_group`, `workflow_dispatch` and `schedule`.
   Under any other trigger (`issue_comment`, `pull_request_target`, `workflow_run`, …) a job runs on input it doesn't
   control, and its ref is usually `main`, whose cache every pull request reads, so it may skip on a pass but never
   saves one. In 0.2.0, one `actions/cache` step restores and saves, and a passing job records under any trigger: if a
   workflow runs on one of those other triggers, generate it with 0.2.1 or later before giving its jobs `inputs`.

Most jobs run these steps through two local composite actions
([#628](https://github.com/DocSpring/cigen/issues/628)) that `cigen generate` writes beside the workflows: `.github/cigen/skip-start` installs
cigen, computes the hash, restores the skip cache and decides, and `.github/cigen/skip-end` records the pass and saves
it. The job carries one `uses:` step for each, in place of six steps, and each of its own steps carries
`if: steps.cigen.outputs.run != 'false'`, so a skippable job takes about 1,600 to 2,300 fewer bytes of the workflow
(1,600 for a job with one step). The steps
inside the actions retain the names above, and GitHub's log shows them under the `uses:` step. The workflow passes
`skip-start` a digest of both files as generated. Its hash step (`cigen hash --skip-actions <digest>`) fails the job
when either file is missing or isn't the generated one (edited by hand, or left from another `cigen generate`), and
adds the digest to the job's hash, so a change to the actions reruns every job that uses them, whatever cigen's
version. `cigen plan` shows the hash with the digest; `cigen explain` shows it without, and says so. A job whose
checkout may not hold the files ([below](#installing-cigen-on-the-runner)) and the entries of a planned GitHub matrix
carry the steps inline instead.

Every run step cigen generates says `shell: bash`, and so do the run steps [modules](/docs/modules/) add: GitHub runs a
step without one with PowerShell on a Windows runner (bash there is Git Bash), and with bash already on Linux and macOS.
A job with a `container:` is the exception: its steps say no shell, so unless the workflow sets `defaults.run.shell`
they run with the container's `sh`, and they use only POSIX `sh` so that they work in an image without bash, such as
alpine. Steps you write keep their own shell. On Windows the install step runs in Git Bash and installs cigen's Windows
build (Arm or x64, from `uname -s`), so from 0.2.1 a Windows job skips like any other
([#45](https://github.com/DocSpring/cigen/issues/45)).

The generated steps look like this (trimmed):

```yaml
# generated: .github/workflows/ci.yml
- id: cigen
  uses: ./.github/cigen/skip-start
  with:
    job: test
    digest: <the digest of both actions>
    hash-args: --job test --base-dir .
    cigen-version: <version>
- run: cargo test
  if: steps.cigen.outputs.run != 'false'
- if: success() && steps.cigen.outputs.run != 'false'
  uses: ./.github/cigen/skip-end
  with:
    job: test
    hash: ${{ steps.cigen.outputs.job_hash }}
    hit: ${{ steps.cigen.outputs.hit }}
```

Inline, the same job's steps are:

```yaml
# generated: .github/workflows/ci.yml
- name: Compute source hash
  id: compute_hash
  run: cigen hash --job test --output job_hash
  shell: bash
- name: Restore skip cache
  id: job_skip_cache
  uses: actions/cache/restore@<commit> # v6.1.0
  with:
    path: ~/.cache/cigen/skip-cache/test
    key: job-skip-${{ runner.os }}-${{ runner.arch }}-test-${{ steps.compute_hash.outputs.job_hash }}
- name: Skip job (cached)
  if: steps.job_skip_cache.outputs.cache-hit == 'true' && github.event_name != 'schedule'
  run: echo 'Job cache hit; skipping remaining steps.' && exit 0
  shell: bash
- run: cargo test
  if: steps.job_skip_cache.outputs.cache-hit != 'true' || github.event_name == 'schedule'
```

A step of yours that reads the skip steps' outputs reads them from `steps.cigen` in a job that uses the skip actions:
`run` (`'false'` when the job skips), `job_hash` and `hit` (`'true'` when the pass was found). cigen rewrites a read of
`steps.compute_hash.outputs.<name>` (a module's release, say) to read the same output through `skip-start`. The other
inline steps' ids aren't there: `steps.job_skip_cache.outputs.cache-hit` reads empty in such a job, so a step that
tests it for `'true'` runs every time. Read `steps.cigen.outputs.hit` instead.

The hash step finds a `cigen.yml` or `.cigen/` config by itself. For a config with any other name, such as
`cigen generate --config ci.yml`, it passes `--config ci.yml`.

## Installing cigen on the runner

The hash step runs `cigen`, so the jobs that skip need it on the runner. `cigen_install` says how they get it.

By default (`release`), a step `Install cigen <version>` (`skip-start`'s `Install cigen` step, in a job that uses the
skip actions) downloads the cigen release whose version generated the workflow, for the runner's OS and architecture
(Linux or macOS, x86_64 or arm64), checks it against the release's `.sha256`, and puts it on `PATH`. A download that
doesn't match its checksum fails the job, before anything can skip. The `.sha256` comes from the same release as the
archive, so this catches a corrupt or truncated download, not a release someone replaced.
Set `CIGEN_RELEASE_URL` on the runner to download from a mirror with the same layout as the GitHub releases.

The script lives in one file that `cigen generate` writes beside the workflows, `.github/cigen/install.sh`, and each
job's install step runs it from the checkout (`sh "$GITHUB_WORKSPACE/.github/cigen/install.sh" <version>`), so a
workflow with many jobs stays under GitHub's limit on a workflow file. The step that records a job's pass runs
`.github/cigen/record.sh` the same way, and so does the step that installs Node under `act` with
[`act: { node: true }`](/docs/configuration/#running-locally-with-act) (`.github/cigen/act-node.sh`). Commit these files
with the workflows; `cigen generate` rewrites them, so a hand edit doesn't survive, and writes only the ones a step
runs, with a `.github/cigen/.gitattributes` that keeps their line endings LF in every checkout, Windows included, where
Git checks text out with CRLF by default (`core.autocrlf`) and `sh` would refuse it. The install step passes
the version it was generated for, and the script fails it when it installs another, so a file left from another
`cigen generate` stops the job rather than install the wrong cigen.

A job's hash covers its steps, not the files they run, so each job that runs a file from `.github/cigen/` checks them
first. One step, right after the checkout, lists the SHA-256 of each file the job runs and compares it with the file
in the checkout. A file that is missing or was edited by hand fails that step, which names the file, before any of them
runs, and so does a runner with neither `sha256sum` nor `shasum`. `skip-end` isn't listed: `skip-start`, which is,
compares both skip actions with the digest the workflow was generated with, and fails the job on a mismatch before
`skip-end` runs. `skip-start` also checks `install.sh` before it runs it, so a job that installs cigen only through
`skip-start` doesn't list `install.sh` either. Under the planner, the plan job checks `install.sh` before it decides
anything. A planned job that doesn't look up its own pass leaves the script to the plan job, and when the plan job
fails, the gate records no pass for that run.

The skip actions are files `cigen generate` writes there too, `.github/cigen/skip-start/action.yml` and
`.github/cigen/skip-end/action.yml`, under the same rules, and a job refers to them from the workspace's root
(`./.github/cigen/skip-start`). Each job's hash covers a digest of both files, and a job fails if the files in its
checkout differ from the ones its workflow was generated with, so leave `.github/cigen/` out of your formatters, as you
do `.github/workflows/` (add it to `.prettierignore`, say). prettier, with either quote style, and yamlfmt's defaults
find nothing to change in them, but another formatter's settings may. Every config in a repository shares these files,
so generate them all with the same cigen release: a config generated by another release rewrites the actions, and the
other config's skip jobs fail until it's generated again.

A job whose checkout may not hold these files, or holds another commit's, has the scripts in its steps instead, and
the skip steps inline rather than the skip actions: a job on a runner cigen can't resolve, a job whose `checkout:` sets
`ref`, `repository`, `path`, `github-server-url`, `sparse-checkout`, `filter` or an option cigen doesn't know, and the
planner's gate job, which checks nothing out. A job on Windows runs the scripts from the checkout like any other (in Git
Bash, whose `sha256sum` checks each one), and has the skip steps inline. If the files are missing anyway (`.github/cigen/`
deleted or not committed), the check after the checkout fails the job. A later step that checks out a ref without them
over the workspace fails the step that runs one. Either way the job records no pass: it never skips on a missing script.

GitHub refuses a workflow file over 512,000 bytes (500 KiB) as a "workflow file issue", and the workflow never runs.
GitHub documents the limit as 500 KB; measured on 5 Dec 2026, a one-job workflow padded with comment lines to exactly
512,000 bytes ran, and the same padded to 512,001 bytes didn't. `cigen generate` checks each workflow it writes against
that limit. Over it, generate fails and writes nothing. It says how many bytes the skip machinery takes, in all and a
job, and what to do: split the jobs into more than one workflow, by groups of jobs that don't need each other, shrink a
matrix, or set `always_run: true` on jobs not worth skipping. At 90% of it (460,800 bytes) generate warns (code
`workflow_size` in `--format json`), so a workflow that grows is caught before it breaks. A simple job with skipping
takes about 970 bytes in all, its own steps included, since its skip steps are in the two actions, so a workflow warns
at 473 such jobs and fails at 525. The error's figure for each job is smaller: it counts only the skip machinery (the
two `uses:` steps and the condition on each of the job's own steps), not the rest of the job. A job that carries the six
steps inline also carries the scripts they run (one whose `checkout:` sets `path`, say), and takes about 5,500 bytes in all. A simple
`skip: planner` job takes about 2,850 bytes: a warning at about 161 such jobs and a failure at 175. Under a merge queue,
which the default `on:` includes, it takes about 3,040 bytes, with [`main` after the queue](#main-after-the-queue): a
warning at about 151 such jobs and a failure at 164. The plan's outputs for a job are named by the job's place in the
plan (`plan_3`, `hash_3`), so a long job id costs no more there than a short one. About 160 bytes of each Linux job are its [runner
speedups](/docs/runner-speedups/) step, which `runner_speedups: false` leaves out.

A repository that builds cigen itself, as cigen's own does to test the commit under review, names the job that builds
it:

```yaml
# cigen.yml
provider: github
cigen_install:
  job: build_cigen
workflows:
  ci:
    jobs:
      build_cigen:
        image: rust:latest
        steps:
          - run: cargo build --workspace && mkdir -p out && cp target/debug/cigen* out/
          - uses: actions/upload-artifact@v4
            with:
              name: cigen-bin
              path: out
      test:
        image: rust:latest
        inputs: 'src/**'
        steps:
          - run: cargo test
```

Every other job in that workflow then needs that job and takes cigen from the `cigen-bin` artifact it uploads. Name it
by its id in the config (`tools/build_cigen` for a job in `jobs/tools/build_cigen.yml`). The job must exist, and must be
in the same workflow as the jobs that skip:

```yaml
# cigen.yml
# error: `cigen_install` names job `build_cigen`, which isn't defined
provider: github
cigen_install:
  job: build_cigen
workflows:
  ci:
    jobs:
      test:
        image: rust:latest
        steps:
          - run: cargo test
```

The install job's build runs only on its own OS and architecture. A job on another one (Windows or macOS, or an Arm
runner, when the install job runs on Linux x64), or one whose runner is an expression cigen can't resolve (`runs-on:
${{ inputs.runner }}`) or a runner group without labels, neither waits for the install job nor
downloads its artifact, and it can't have `inputs`: `cigen generate` refuses them, since its hash step would run that
build. A job on such a runner can state its platform with [`runner_platform`](/docs/jobs/#image), and then counts as
on that platform. A GitHub matrix
whose entries pick the runner (`${{ matrix.os }}`) counts each entry, filled in from the entry's value: a nested key
(`${{ matrix.platform.runs-on }}`), a key in any case (`matrix.OS`) or indexed (`matrix['os']`), and a list of labels
as the value. A matrix value that is a map can't be resolved either. Run such a job on every commit, or leave out `cigen_install`
so every job installs the release for its own runner.

cigen reads the OS from the runner's labels (`windows-*`, `macos-*`, or `windows` or `macos` among a self-hosted
runner's labels); any other runner counts as Linux. A runner group without `labels:` counts as unknown, since it can
hold Windows or self-hosted runners. It reads the
architecture where the labels name it: `-arm` on GitHub's Ubuntu and Windows images (x64 otherwise), `macos-13` and
older, `-large` and `-intel` for Intel Macs (Arm otherwise), and `ARM64` or `X64` among a self-hosted runner's labels.
Depot's runner labels read as the GitHub label they mirror: `depot-ubuntu-24.04-arm-16` as
`ubuntu-24.04-arm`, `depot-windows-2025` as Windows x64, and `depot-macos-15` as an Arm Mac. Only the labels Depot
documents are read; any other `depot-` label (`depot-macos-13`, `depot-ubuntu-24.04-gpu`) is a runner cigen can't
resolve. A runner whose labels don't name an architecture counts as able to run the build. When cigen can't tell the
install job's own platform (its runner is an expression, or a matrix over several), only Linux jobs may take its build:
`cigen generate` refuses `inputs` on any other job.

## The planner

From 0.2.1, a workflow with `skip: planner` decides which jobs run before any of them starts,
so a job that passed with the same hash never gets a runner:

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    skip: planner
    jobs:
      build:
        image: rust:latest
        inputs: ['src/**', 'Cargo.*']
        steps:
          - run: cargo build
      test:
        image: rust:latest
        needs: [build]
        inputs: ['src/**', 'tests/**']
        steps:
          - run: cargo test
```

In a `.cigen/` directory, `skip: planner` goes in the workflow's settings, `.cigen/workflows/ci.yml`.

cigen adds two jobs to the workflow, both on `ubuntu-latest`:

- **`cigen_plan`** runs first. It checks out (in full, or [sparse](#a-sparse-planner-checkout) when you ask), installs
  cigen, and hashes every planned job (`cigen plan --github-hashes`, the hash each job's own `cigen hash --job` gives). It looks each hash up
  with a lookup-only `actions/cache/restore` under `cigen/1/0/<job>/<hash>`, then writes `run` or `skip` for every job
  at once (`cigen plan --github-decide`), with the reasons in the step summary. A job that a running job needs runs too,
  since a skipped job leaves no outputs or artifacts behind, unless it's in the running job's
  [`after`](/docs/jobs/#after), which takes nothing from it. "Re-run all jobs" runs every job, and so does a scheduled
  run (a schedule exists to run unchanged code again) and a manual run with `cigen_force` ticked. When the workflow's
  `on:` has `workflow_dispatch`, cigen declares that boolean input on it (off by default), next to any inputs of your
  own; a `cigen_force` input you declare yourself is kept as you wrote it. cigen never adds the trigger itself.
- **`cigen_gate`** runs last, whatever happened (`if: always()`), and needs every job in the workflow and the planner.
  It fails when any job failed or was cancelled, and when one was skipped for no reason a skip may
  have. A job may skip when the plan skipped it, when its own `if` may be false, or when a job it needs skipped for such
  an `if` in that run (its own, or one further up): on a pull request, a deploy that runs only on main skips, and so do
  the jobs after it, but on main, where the deploy runs, the jobs after it must run too. An `if` of status functions
  only that's true while every job it needs passes (`always()`, `!cancelled()`, `success()`, `success() || failure()`)
  explains no skip. One that's still true when a job it needs skipped (`always()`, `!cancelled()`, `!failure()`) runs
  whatever its needs did, so no need's skip explains its own either. A job whose `if` GitHub reads as written (one that
  calls `failure()`, `always()` or `cancelled()`, or any job with no planned job before it) and also needs `success()`,
  such as a test report's `success() || failure()`, skips with any job up its chain that skipped, as GitHub's
  `success()` does, a job the plan skipped included. The gate reads a status function only on its own, joined by `!`,
  `&&` and `||`: one it can't see into, such as `failure() == false`, is a config error. A job skipped because a job it
  needs failed fails the gate through that need. The gate evaluates a job's own `if` again in its run, with each status function set to what it returns when every need passed, when one skipped and when one
  failed, and reads the value for what the jobs it needs did in that run. An `if` that was true there doesn't explain
  the job's skip, which then needs the plan or a job it needs. One that was true after a skipped need runs the job past that skip, and one that was true after a
  failed need runs it past a failed planner. Only an `if` that reads `github` (but `github.job` and `github.action*`),
  `vars`, `inputs` and the `needs` of the jobs the gate checks is evaluated again, with no `[...]` index. Any other
  `if` that may be false explains any skip, as before. Any other skip, of a job whose plan was `run` or of a job the planner
  leaves out, means a condition went wrong and the job never ran, so the gate fails and names it. The planner failing or
  timing out never fails the gate: with no plan, every job runs, and the gate judges them. GitHub's `failure()` and
  `success()` read the planner too, so a job after a planned one whose `if` GitHub reads as written (`!failure()`,
  `!cancelled() && success()`) skips then, and the gate takes the planner's failure as the reason. The check is
  `cigen gate-check`, so the gate puts cigen on its runner (from the [install job](#installing-cigen-on-the-runner)'s
  artifact, or the release); if that fails, the gate fails and says so, even when the runner already has another cigen
  on its `PATH`. When a run is cancelled, GitHub cancels every job that hadn't started yet (unless its `if` has
  `always()` or `cancelled()`) rather than skipping it, so a cancelled run never shows a green gate. It's never skipped
  itself. It also records the pass of each planned job that passed, under the hash that job computed, on the same
  triggers that record in the per-job flow. A planned job passed when its last step, `Mark the job passed`
  (`if: success()`), ran: a job with `continue-on-error: true` that fails reports `success` to the jobs that need it, so
  the gate can't tell from its result, and its failure is never recorded as a pass.

Each instance of a cigen [`matrix:` job](/docs/jobs/#matrix) is planned on its own, with its entry in its hash, as its
own hash step has it.

Each planned job runs unless its plan is exactly `skip`, after the jobs it needs passed or were planned away. Its own
`if:` still applies, added to the generated condition. A job after a planned one that the planner leaves out (it needs a
planned job, directly or through other jobs) gets the same condition without the plan, so it still runs when the planner
fails: GitHub would otherwise skip every job that depends, however indirectly, on a job that failed. That condition
reads only the jobs it needs, as GitHub's `needs` does, so behind a need whose `if:` runs it after a failure
(`always()`, `!cancelled()`) it also waits for a job cigen adds, `cigen_behind_<need>`. That job
waits for every job the need waits for, runs only when one of them failed or was cancelled, and then fails, so a failure
anywhere behind the job still skips it, as GitHub's own rule would. On a green run it's skipped and takes no runner. It
doesn't wait for the planner, so a failed planner still runs every job. It hashes itself with
`--expect <the planner's hash>`, so a difference prints a warning annotation (a cigen bug); it records under its own
hash either way. A job the planner couldn't hash runs, and prints a notice saying so in place of the warning.

**Make `cigen_gate` the only required check.** A job the planner skips shows as skipped, and while GitHub counts a
skipped required check as passing, other tools that read check runs may not, and a job that didn't run proves nothing on
its own. The gate reports on every run, and fails when any job failed or was cancelled. A workflow that waits for other
checks, as cigen's docs deploy does, should wait for `cigen_gate` too. With more than one workflow using
`skip: planner`, each gate is named `cigen_gate_<workflow>` (`cigen_gate_ci`), so each workflow has its own check;
adding a second planned workflow renames the first one's gate, so update the required checks with it.

#### A required check's name

Branch protection and rulesets require a check by its name.
A project that already requires one, such as a job that `needs` the others and checks their results, would otherwise
have to change its required checks at the moment the new workflow merges. Give the workflow's gate that name instead,
and drop the old job:

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    skip: planner
    planner:
      gate_name: ci-required
    jobs:
      test:
        inputs: ['src/**']
        steps:
          - run: cargo test
```

The gate's job is still `cigen_gate` (or `cigen_gate_<workflow>`), and it reports its check as `ci-required`, GitHub's
job `name:`, so a renamed gate (above) leaves the check's name as it was. A required check matches by name in every
workflow of the repository, ignoring case, so `cigen validate` refuses (`invalid_gate_name`) a `gate_name` at the top
level, an expression, one with spaces at either end or invisible characters (control, zero-width and bidirectional characters, no-break spaces), one that starts with `cigen_` (the jobs cigen
adds, such as another workflow's `cigen_gate_<workflow>`), one two workflows share, and one any job of any workflow
can report a check under: its generated id (a staged job's `lint` or `check_lint`, each instance of a `matrix:`), its
`name:` (a `${{ }}` in it matches anything; a number, as GitHub writes it, such as `1.0` as `1`), its GitHub matrix's checks (`<name> (…)`) or its `when_skipped`
stand-in's (`<name> (skipped)`). Any of those could pass the required check in the gate's place.

The gate records the passes, not each job, because the Actions cache files an entry under a version that includes its
compression method: zstd when the runner has it, gzip when it doesn't. A marker a job saved from a container without
zstd would never match the planner's lookup, so the planner and the gate both run on the same runner. Nothing in a
job's hash reads the runner's environment except git's settings for line endings and filters. cigen hashes each file
by its git object ID together with the settings that decide what a checkout writes: its `text`, `eol` and `filter`
attributes, and `core.autocrlf`. So hashing in the planner gives the hash the job gets.

GitHub's Windows runners check text files out with CRLF (`core.autocrlf=true`). The planner hashes a job on a
GitHub-hosted Windows image (`windows-latest`, `windows-2025`, `windows-11-arm`) with that setting, so it plans Windows
jobs too. A file committed with CRLF, or a `.gitattributes` change, still reruns the job, though
the Windows checkout may write the same bytes. If a runner's settings differ from what the planner assumed, the job's
own hash differs, and it records its pass under that, so the plan runs it.

#### The planner's runner

The planner and the gate run on `ubuntu-latest` unless `planner: { runs_on }` names another runner: one label, or the
list of labels a self-hosted runner must all have. At the top level it applies to every `skip: planner` workflow. A
workflow's own `planner:` sets only the keys it names, and the rest come from the top level.

```yaml
# cigen.yml
provider: github
planner:
  runs_on: ubuntu-24.04-arm
workflows:
  ci:
    skip: planner
    jobs:
      test:
        image: rust:latest
        inputs: ['src/**']
        steps:
          - run: cargo test
  nightly:
    skip: planner
    planner:
      runs_on: [self-hosted, linux]
    jobs:
      audit:
        image: rust:latest
        inputs: ['src/**']
        steps:
          - run: cargo audit
```

The jobs keep their own runners. The planner's runner must be Linux, with bash, git and network access to download
cigen. Each job hashes itself again and records its pass under its own hash, so a planner that sees more files than the
job, or different bytes, only makes the job run. A planner that sees fewer files could skip a job whose inputs changed:
macOS's default filesystem ignores case, so two tracked paths that differ only in case check out there as one file. So
cigen refuses a label that names macOS or Windows anywhere (`macos-15`, `self-hosted-macos`, `mac-mini`, `osx`,
`darwin`, `windows-latest`, `win64`; a Windows checkout's text is CRLF too), an expression (cigen can't tell which
runner it picks), a container image, and `runs_on: { group: … }` (runner groups aren't supported). A label can't prove
the OS, and a Linux runner's workspace can ignore case too (ext4's casefold, a directory mounted from a Mac). So the
planner also checks where it runs: on a runner that isn't Linux, or in a workspace where a file it writes is found
under its name in other case, it warns and plans every job to run, and each job's `cigen hash` notice says which.

Changing the runner can make every job run once, when the new runner saves cache entries under another compression
method. The same goes for a list of self-hosted labels that matches machines with different compression tools (zstd on
some, gzip on others): a marker the gate saved on one never matches the planner's lookup on another, so jobs run that
could have skipped. That costs time, never a false skip.

On GitHub's free plan for organizations, hosted jobs wait in a queue the organization's other runs share, and every
planned workflow waits for its planner before any job starts. On a busy organization that adds the queue's wait to
every run, unless the planner runs elsewhere: a larger, third-party or self-hosted runner.

GitHub's 1-vCPU runner, [`ubuntu-slim`](https://github.blog/changelog/2026-01-22-1-vcpu-linux-runner-now-generally-available-in-github-actions/),
can run both: `planner: { runs_on: ubuntu-slim }`. It has zstd, as `ubuntu-latest` does, so the gate's cache entries
match the planner's lookups. It's slower, though, and both jobs sit on every run's path: the planner before any job
starts, and the gate before the required check reports. Over three runs of a two-job workflow
([cigen-dev/planner-runner-probe](https://github.com/cigen-dev/planner-runner-probe), cigen 0.3.0), the planner took
12–15 seconds on `ubuntu-slim` against 7 on `ubuntu-latest`, and the gate 6–13 against 5–8. So cigen keeps
`ubuntu-latest` as the default. `ubuntu-slim` costs less a minute and has a shorter job time limit, by
[a third-party report](https://qiita.com/Nozomuts/items/be0a6e1cf2b4f42c2a70); check GitHub's
[runner pricing](https://docs.github.com/en/billing/reference/actions-runner-pricing) and
[runner limits](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) before relying on either. A
gate that records many jobs takes a second or two for each, so a limit matters more there. `planner: { runs_on }` moves
the planner and the gate together: one can't run on a different runner from the other
([#561](https://github.com/DocSpring/cigen/issues/561)).

If the planner goes wrong, everything runs. A lookup that fails counts as a miss. A planner that crashes, times out or
never starts leaves its outputs empty, and every job runs, while the gate still checks them. The gate then warns that
skipping was off for the run, with a `::warning::` annotation and a note in the run's summary, so a broken planner
doesn't go unnoticed; the warning never fails the check, which still judges the jobs alone. On CircleCI, a `cigen plan`
that fails in the setup job continues with every job and prints a warning there. (A planner that times out ends
`cancelled`, which makes GitHub mark the whole run failed, though the gate passes once every job has.) A run cancelled
while the planner runs is cancelled whole, and the gate fails.

### An HTTP pass store

By default the planner and the gate keep passes in the GitHub Actions cache. A store that speaks cigen's pass-record
protocol can keep them instead: one that never evicts after 7 days, that pull requests read `main`'s passes from in
one lookup, and that only trusted runs can write to. Name it at the top of the config:

```yaml
# cigen.yml
provider: github
pass_store:
  url: https://store.example.com/cigen
  generation: 0 # bump it to start over: passes from another generation are never found
workflows:
  ci:
    skip: planner
    jobs:
      test:
        image: rust:latest
        inputs: ['src/**']
        steps:
          - run: cargo test
```

`cigen_plan` then looks every planned job up in one request (`cigen plan --github-decide --store-url`), and `cigen_gate`
installs cigen and records the jobs that passed (`cigen record`). Both sign in with the run's GitHub OIDC token, so both
jobs get `permissions: { id-token: write }`, and the planner `contents: read` to check out (and `actions: read` with a
`cigen_install` job). A workflow another one calls (`on: workflow_call`) gets only the permissions its caller grants, so
the calling job must grant `id-token: write`. The store decides each pass's scope from that token: a push to the default
branch writes passes every run reads, and any other ref passes only it reads, so a pull request can't make `main` skip.
The URL must be HTTPS, with no user info. Jobs' hashes don't change.

Every way the store can fail runs the job: no token, the store down or slower than 2 seconds a request (10 for the whole
lookup), any answer but the protocol's. A record that fails, or a store over its quota, is a warning: the gate still
judges the jobs alone. You can run your own store, use [a bucket](#an-s3-or-r2-bucket), or use VisualCI's.

VisualCI runs a free store for GitHub Actions, with no account or token to create:

```yaml
# fragment
pass_store:
  url: https://api.visualci.com/cigen
```

- A pass holds the key cigen computed, the job's name, and the commit and ref from the run's token. It also holds a
  link to the run, the run's attempt number, cigen's version, and when the pass was recorded and last found. It holds
  nothing from the job itself: no logs, artifacts or source code.
- A private repository needs VisualCI's GitHub App. Without the App, every pass stays in its own branch's scope, so
  nothing skips on the default branch and pull requests can't use the default branch's passes.
- Each repository owner can hold 50,000 passes, record 5,000 an hour and look up 600 times a minute. Over a limit, a
  record isn't held and a lookup is answered 429, so the job runs. A limit never fails a build.
- A pass is deleted 30 days after it was recorded or last found.

VisualCI's [cigen reference](https://visualci.com/docs/reference/cigen/) has the details.

### An S3 or R2 bucket

The passes can also live in an S3-compatible bucket you own (AWS S3, Cloudflare R2, MinIO), one small object per pass.
Name it under `pass_store:` in place of `url`:

```yaml
# cigen.yml
provider: github
pass_store:
  s3:
    bucket: my-ci-passes
    region: auto # an AWS region for S3; `auto` for R2
    endpoint: https://ACCOUNT_ID.r2.cloudflarestorage.com # your account ID; leave out for AWS
    prefix: ci/ # optional: put before every pass's key
  generation: 0
workflows:
  ci:
    skip: planner
    jobs:
      test:
        image: rust:latest
        inputs: ['src/**']
        steps:
          - run: cargo test
```

A bucket has no server to decide who may write, so cigen splits the keys:

- **A read-only key in the repository's secrets**, `CIGEN_S3_ACCESS_KEY_ID` and `CIGEN_S3_SECRET_ACCESS_KEY`. Every
  pull request from a branch of the repository can read these.
- **A key that can write, in an environment** named `cigen-pass-write` (or `write_environment:`), under the same two
  names. In the environment's settings, set **Deployment branches and tags** to the trusted branches: your default
  branch, or `trusted_branches:` if you list them. Add no other protection rule.

**The repository's key must never be able to write.** A read key with `s3:PutObject` (or an R2 token with Object Read &
Write) lets any pull request from a branch of the repository write passes that `main` trusts and skips on.

On AWS, give each key an IAM user of its own. The read key's policy, for bucket `my-ci-passes` and prefix `ci/`:

```json
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Effect": "Allow",
      "Action": "s3:GetObject",
      "Resource": "arn:aws:s3:::my-ci-passes/ci/*"
    },
    {
      "Effect": "Allow",
      "Action": "s3:ListBucket",
      "Resource": "arn:aws:s3:::my-ci-passes",
      "Condition": { "StringLike": { "s3:prefix": "ci/*" } }
    }
  ]
}
```

The write key's is the same with `"Action": ["s3:GetObject", "s3:PutObject"]` in the first statement. `s3:ListBucket`
makes a missing pass answer 404 instead of 403; cigen reads both as a miss. Neither key needs `s3:DeleteObject`: the
lifecycle rule below deletes old passes.

On Cloudflare R2, create two API tokens (the **R2 object storage** page, **Manage** next to **API Tokens**), each
scoped to this bucket alone: one with **Object Read only** for the repository's secrets, and one with **Object Read &
Write** for the environment. Use each token's Access Key ID and Secret Access Key. R2 scopes tokens by bucket, so give
the passes a bucket of their own.

`cigen_plan` reads with the repository's key. `cigen_gate` names the environment, with `deployment: false` so no
deployment is created, only on a push to a trusted branch (the default branch unless `trusted_branches:` lists them),
and records only then. A pull request's gate names no environment, so it never holds the write key, and its passes are
never written: a pull request skips on what the trusted branch passed, and can't make it skip. A pull request that
edits the workflow to name the environment is refused by its deployment branches before any step runs; one that runs
`cigen record` anyway holds only the read key, and `cigen record` writes nothing to a bucket except on a trusted push.
Other triggers (`pull_request_target`, `workflow_dispatch`, `schedule`) read and never record.

Each pass is a JSON object at `<prefix><repository id>/cigen/<scheme>/<generation>/<job>/<hash>` that names its own
key, so repositories that share a bucket and prefix never read each other's passes. The planner
asks for each planned job's object, 8 at a time; an object whose body names another key isn't a pass. The endpoint must
be HTTPS with no user info (plain HTTP only to `localhost`), and the planner needs no OIDC token.

**Expire old passes with a lifecycle rule.** cigen never deletes passes. Add a rule to the bucket that expires objects
under the prefix after 30 days (S3: a lifecycle expiration rule; R2: an object lifecycle rule). A pass then expires 30
days after it was written, not after it was last used: a job whose inputs haven't changed in 30 days runs again on the
next push to the trusted branch, which records it again, and pull requests in between run it too.

Every way the bucket can fail runs the job, with a warning: no keys (a fork's pull request gets no secrets), the bucket
down, slower than 2 seconds a request (10 for the whole lookup), a 5xx or a redirect, or an object that isn't a pass. A
key that can't read looks like an empty bucket: S3 answers 403 for a missing object when the key can't list the bucket,
so cigen counts a 403 as a miss, and warns only when every key is refused (a key without `s3:GetObject`, or a wrong
secret). Every job then runs and nothing breaks, so check the planner's warnings after you set the keys up. A record
that fails is a warning: the gate still judges the jobs alone.

The environment is different: GitHub applies its rules to the gate before any step runs, so two settings break the
required check itself, on every trusted push:

- **Deployment branches that leave out a trusted branch.** GitHub refuses the gate on a push to that branch, and the
  check fails. Make the deployment branches exactly the trusted branches.
- **Required reviewers or a wait timer.** The gate waits for an approval, or the timer, on every push to the trusted
  branch, and the check waits with it. Use no protection rule but the deployment branches.

### Jobs the planner leaves out

The planner leaves some jobs out, and they run on every commit (checking their own pass in the job, as before, when they
have `inputs`): jobs with `skip: in_job`, jobs with [`always_run: true`](/docs/jobs/#always_run) (which never check a
pass), jobs without `inputs` or that need one without them, jobs that run GitHub's own matrix (`github: { strategy }`)
from an expression, with `continue-on-error`, or with a runner, container, image or service that reads `matrix` (below),
jobs whose `checkout` options give other files than the planner's checkout (below), jobs on a Windows runner that
isn't one of GitHub's hosted images, such as a self-hosted one or a runner group (the runner's own git settings decide
its checkout's line endings), Windows jobs that set `core.autocrlf` or `core.eol` themselves, jobs on a runner cigen
can't resolve (unless the job states its platform
with [`runner_platform`](/docs/jobs/#image) and its runner reads only `github`, `vars` or `inputs`), jobs on a
runner that [doesn't fix an architecture](/docs/jobs/#image), such as `[self-hosted, linux]` or
`macos-latest`, unless [`runner_labels`](/docs/jobs/#runner-labels) maps the label, jobs that need a job whose runner reads `needs`, `strategy` or `matrix`, which [only that job can
evaluate](/docs/jobs/#image), jobs whose hash reads a file git doesn't track, which only the job's own runner can hash, and the
`cigen_install` job. **Every job they need runs too**, on every commit, since they always run: a job without inputs, or
with a GitHub matrix the planner leaves out, that needs your build job keeps that build from ever skipping. Give such a
job `inputs`, or a cigen [`matrix:`](/docs/jobs/#matrix) in place of a GitHub matrix built from an expression, to let
its needs skip. A self-hosted Windows job doesn't have that option: whatever it needs (a Linux build job that feeds a
Windows test job, say) runs on every commit, while the Windows job itself still skips when its inputs are unchanged. To
let such a build job skip, give it `skip: in_job`: it then starts on every commit but checks its own pass and stops
early on a hit.

A GitHub matrix whose entries run on more than one OS has a runner that reads `matrix`, so the planner would leave it
out, and every entry would get a runner on each push. cigen splits such a matrix into a job per entry, which the
planner skips on its own. Each part's check name is the one GitHub gave its entry
(`test (ubuntu-latest)`, or the job's `name:` with the entry's values filled in), so required checks still match, and
a job that needs the matrix job needs every part. The parts lose `fail-fast`: a failing part doesn't cancel the others.

cigen leaves the matrix whole when the split would change something the workflow reads: the job has `outputs`, a job
that needs it reads its `needs` context (`needs.<job>.result`, `toJSON(needs)`), it reads the `strategy` context, its
`strategy` sets `max-parallel`, its entries name a matrix key differently in their check names, or cigen can't fill in
a `matrix` expression for each entry. `cigen generate` and `cigen validate` then warn with the reason, as
`mixed_os_matrix`. Write such a job as a cigen [`matrix:`](/docs/jobs/#matrix) to let its entries skip. It also stays
whole when one of its parts has a step cigen can't read, such as a `run:` of several commands with no `shell` on
Windows, which is a PowerShell script. When the reason is a job that reads its `needs` context, such as a required
check over `toJSON(needs)`, let `cigen_gate` stand in for that check, or move the matrix job to its `after` if it
takes nothing from it; then cigen splits the matrix.

**A job that runs GitHub's own matrix is planned as one unit**. 0.2.2 leaves every such job out. The planner looks up
one pass for all its entries, under the job's hash without an entry, which covers the `strategy` block as written (axes,
`include`, `exclude`, `fail-fast` and `max-parallel`) and the jobs it needs. The gate records that pass only when the
job succeeded, so only when every entry did, and, for a job with modules or an action by tag or branch, only when every
entry installed the toolchains and ran the action commits its hash covered. When the plan runs the job, each entry still
checks its own pass and skips its steps if it has one, so a rerun after one entry failed runs that entry and the ones
that didn't finish. An entry looks its pass up only when the plan skips every job that downloads artifacts from it,
directly or through other jobs, and never when one the planner leaves out downloads from it: a downloader that runs
finds every entry's artifacts. The planner leaves the job out, and its entries check their own
passes as under `skip: in_job`, when:

- its `strategy` has an expression (`matrix: ${{ fromJSON(needs.gen.outputs.matrix) }}`): its entries aren't known
  when the planner hashes, and the hash would cover the expression's text, never its value;
- it has `continue-on-error`, which lets the job succeed with an entry that failed;
- its runner, container, image or services read `matrix`, which the planner can't resolve without an entry.

A job whose `if:` calls `always()`, `failure()` or `cancelled()` decides for itself what its needs' results mean, so
the planner leaves it out and its `if:` alone, and doesn't run the jobs it needs for it: a notify job with
`if: failure()` doesn't stop the jobs before it from skipping. GitHub's `failure()` is true when any job before it
failed, `cigen_plan` included, so such a job also fires when the planner crashes, though every job then runs and may
pass; `if: contains(needs.*.result, 'failure')` reacts only to the jobs it needs. `success()` only repeats GitHub's
own check, which a job the plan skipped would fail, so cigen replaces it with the planner's checks on the jobs it
needs, and plans the job like any other.

A job that downloads artifacts (`actions/download-artifact`) and whose `if:` calls `always()` or `!cancelled()`, but not
`failure()` or a bare `cancelled()`, is the exception: a report that runs `if: ${{ !cancelled() }}` to show what its
needs did would find nothing to download from a job the plan skipped. The planner plans it instead, so it runs the jobs
it downloads from whenever it runs, and it skips only when they all skip too. It keeps its own `if:` (the generated one
is `(!cancelled()) && <the plan says run>`), so it still runs when a job it needs failed, and then records no pass: it
passed on a broken job's output, so the next run, with the same inputs, runs it and that job again. The same goes for a
cancelled run, and for a job it needs that was skipped by its own `if:`: it records a pass only when every job it waits
for, directly or not, passed in that run. A job that runs only when something failed or was cancelled (an `if:` of
nothing but `failure()` and `cancelled()`) is the one need that may be skipped, as it is on every green run. Without
`inputs` (or with another reason the planner leaves a job out) it can't be planned, so it runs on every commit, and so
does every job it needs; `cigen generate` warns. A job that downloads artifacts and runs only when something failed or
was cancelled (`failure()`, or `cancelled()` without `!`) can't pass on a green run, so it stays out of the plan, and
`cigen generate` warns if it downloads from a job the plan may skip: let its downloads tolerate a missing artifact.

#### A sparse planner checkout

With `planner: { checkout: sparse }`, at the top level or on a workflow, the planner checks out
only what it reads from disk. In cone mode that's the config's folder, `.cigen/` and `.github/cigen/`, with every file
at the root (`sparse-checkout`), as a partial clone (`filter: blob:none`), so it downloads no other file's contents.
cigen reads any other file it hashes (a lockfile, a version file, a script a step names, a symbolic link and what it
leads to) from git as the commit has it. It fetches that file's blob with the run's token, which the planner's hash
step passes as `CIGEN_CHECKOUT_TOKEN: ${{ github.token }}` (see [inputs](/docs/inputs/)). The hashes are the ones a full
checkout gives, except in the cases below, and each job's own checkout stays whole. When the planned jobs share a
`filter` of their own (below), the planner uses theirs.

A local action the checkout left out, whose steps use `$GITHUB_ACTION_PATH`, and a step's script reached through a link
to a folder the checkout left out (`bin -> scripts`, `run: sh bin/run.sh`) are read from git, as a full checkout
would have them. A script named through a link inside the project counts as the file it leads to (`scripts/run.sh`),
in a full checkout too. Anything else a step names through such a link that cigen can't follow yet makes its job
always run (its hash is a value used once, with a warning), never skip wrongly. One case remains: a `.cigen` that is
itself a link to a folder outside the checkout doesn't load, so every job runs.

A [command input](/docs/inputs/#command-inputs) is the exception: the plan runs its command, and a command reads the
checkout, not git. So each command input needs `reads:`, the globs of the files it reads. Their
folders join the sparse checkout, with the folder of each script path the command names, and they count as the job's
file inputs. `cigen generate` refuses a command input without `reads:` under a sparse planner checkout.

```yaml
# fragment
planner:
  checkout: sparse
```

On CircleCI the setup job is the planner, and it plans every workflow, so only the top-level `planner:` sets its
checkout: `planner: { checkout: sparse }` checks out the config's folder, `.cigen/` and `.circleci/` (where the
continuation reads the generated config), with every file at the root, as a blobless partial clone. The setup job
starts the repository itself (a step named "Prepare a sparse checkout") and then runs the usual shallow checkout
command, with `--filter=blob:none` added to its fetch options: `circleci: { checkout: { fetch_options } }` if you set
them, otherwise the command's `--depth 10`. In place of CircleCI's built-in checkout, the shallow checkout writes
the published SSH host keys of github.com, bitbucket.org and gitlab.com and, when CircleCI provides one, the project's
checkout key (`$CHECKOUT_KEY`), which the repository is set to use
([on CircleCI](/docs/providers/#circleci)). Without one, ssh uses the keys in the job's SSH agent, where CircleCI may
load the checkout key instead, and the step warns only when the agent holds no key either. cigen fetches each blob it
reads over the same remote with that key, so no token is needed. A remote on another host needs its host key added, with
`circleci: { checkout: { keyscan_* } }` or a step of your own. Every other job's checkout, the recorder's included,
stays whole. `runs_on` and a workflow's own `planner:` don't apply on CircleCI: set the setup job's image with
`circleci: { setup_options: { image, resource_class } }`. With both providers, a workflow's planner can't set a
`checkout:` other than the top-level one.

It's off by default because each file cigen reads from git costs a fetch, and on a small repository the fetches cost
more than the checkout saves. Measured on a Linux build machine, three runs each, with the planned jobs' real
arguments and identical hashes in both checkouts:

| Repository                          | Full: checkout, hash | Sparse: checkout, hash    |
| ----------------------------------- | -------------------- | ------------------------- |
| cigen (3 MB `.git`, five jobs)      | 1.1 s, 1.2 s         | 0.9 s, 3.1 s (5 fetches)  |
| Vite (14 MB `.git`, its `lint` job) | 1.2 s, 0.3 s         | 1.3 s, 6.0 s (14 fetches) |

Turn it on when the full checkout takes much longer than a few seconds (a large history of big files, a monorepo with
many packages the planned jobs don't read) and the planned jobs read few files outside the config: the planner then
saves most of the checkout and spends a fetch round trip, a few tenths of a second each, per batch of files it reads.
On a repository like the two above, leave it off: their full checkouts take about a second. Vite's `lint` job reads
six tracked symbolic links, some to directories: their text and what they lead to come from git too, so it skips in a
sparse checkout as it does in a full one, but each file a linked directory holds is fetched on its own.

#### Checkout options

The planner hashes the files at the commit the workflow runs for, so it plans a job only when the job's checkout gives
the same files and nothing else the job might read:

- Options that don't change the files (`persist-credentials`, `show-progress`, `set-safe-directory`, `token` and the
  `ssh-*` options), and the defaults written out (a positive `fetch-depth`, `fetch-tags: false`, `clean: true`), never
  keep a job out.
- `lfs` and `filter` are fine when every job the planner plans sets the same values: the planner then
  checks out with them too. When planned jobs disagree, the planner checks out the default way and leaves out every job
  that sets any. A value from an expression (`${{ env.LFS }}`) always runs the job (below).
- These always leave a job out:
  - `ref`: the job checks out another commit, while its steps come from this commit's workflow, so a hash of the ref's
    files could skip a job that has changed;
  - `path`, `repository` or `github-server-url`: the job's files are another tree, or elsewhere;
  - `sparse-checkout` (or `sparse-checkout-cone-mode`): the job has only some of the files;
  - `fetch-depth: 0` (or any value but a positive number) and `fetch-tags: true`: the job may read history or tags
    (`git describe`, release notes), which no input covers;
  - `clean: false`: a self-hosted runner may leave an earlier run's files in the workspace;
  - an option cigen doesn't know.

`ref`, `path`, `repository`, `github-server-url`, `sparse-checkout` and an option cigen doesn't know, and
an expression in any option but the ones that never change the files and the history options
(`token: ${{ secrets.TOKEN }}` is fine), also turn off a job's own skip under `skip: in_job`: its hash would read
another commit's files, or not all of this one's, and a change to the job could skip on an old pass. Such a job runs on
every commit in both modes, and so does every job that needs it, directly or through other jobs, as with
[a job without inputs](#jobs-that-need-a-job-without-inputs). `cigen explain` says so, and `cigen plan` gives it as the
job's reason. An expression always counts, even one that names this commit: `ref: ${{ github.sha }}` runs the job every
time.

An `actions/checkout` step in the job's own `steps:` (any version, its name in any case) is read for the options that
move the tree: its `ref`, `path`, `repository`, `github-server-url`, `sparse-checkout`, an option cigen
doesn't know, or an expression turn off the job's skip in both modes, as under `checkout:`. Its history and clean
options (`fetch-depth`, `fetch-tags`, `clean`) don't leave the job out of the plan the way they do under `checkout:`.
Only `actions/checkout` steps are read: a fork or a wrapper of the action, or a `run:` step that runs `git checkout`,
isn't seen, so a job that checks out another tree that way can skip on files it didn't build. Leave out such a
job's `inputs`, so it always runs.

On GitHub Actions, cigen also checks the checkout before it hashes. `HEAD` must be the commit the
workflow runs for (`$GITHUB_SHA`), no tracked file may differ from it, and git mustn't be told to stop looking at one
(`git update-index --assume-unchanged`, or `--skip-worktree` on a file still on disk, which hide an edit; a file a
sparse checkout left off the disk is fine, since nothing on disk can differ from it). When a check
fails, the hash is a value used once and the job runs, with a warning that says why. That covers a checkout action that
left another commit, or the wrong files, whatever its options. The planner checks its own checkout the same way: when
the check fails, it plans no job and every job runs, each saying why. Untracked files don't count, since cigen's caches
and the tools a job installs land in the workspace. Off GitHub Actions (`cigen hash` on your machine, or CircleCI),
nothing is checked. A submodule whose `.gitmodules` entry sets `ignore = all` isn't checked either: the hash reads a
submodule's pin, not its files.

A job's hash covers the repository's own files, not what's inside its submodules (`cigen hash` reads the files the
repository's git tracks, and a submodule's files aren't among them, so listing them in `inputs` doesn't help). It reads
each submodule's pin instead: the commit the repository points it to. A job whose checkout sets `submodules` (`true`,
`recursive`, anything but `false`), in `checkout:` or in an `actions/checkout` step, hashes every submodule's pin
whatever its `inputs` say, so it skips until a commit moves one. A pin fixes the submodule's own
submodules too. It hashes `.gitmodules` as well, since a new `url` or `update = none` changes what the checkout fetches
at the same pins. A step that runs `git submodule` (`git submodule update --init`) counts the same way, when
`trust_inputs` or `strict_inputs: false` lets cigen read it. `cigen explain` lists each pin as a `submodule pin`, and
`.gitmodules` as the `submodule settings`. A step in a local composite action the job uses counts too, and so does
one in an action that action uses.

When the planner can plan none of a workflow's jobs, the workflow gets no planner and every job runs on every commit.
`cigen generate` and `cigen validate` warn about it and give each job's reason (`cigen validate --format json` lists the
warnings under `warnings`).

## Floating toolchains

A job that uses the [`rust` module](/docs/modules/) with a channel that moves (`stable`, `beta`, `nightly`, or a version
without its patch number, such as `1.80`) would keep its hash when a new Rust comes out, and keep skipping even if the
new compiler breaks it. So when cigen hashes the job, it asks the Rust dist server what the channel is today
(`static.rust-lang.org/dist/channel-rust-<channel>.toml.sha256`) and hashes the answer. A new release, point releases
and each nightly included, changes the hash, and the job runs. The channel comes from `toolchain:` or from the toolchain
file (`rust-toolchain.toml` or `rust-toolchain`), and the module's default, with neither, is `stable`.

- An exact toolchain (`1.80.1`, `nightly-2026-12-01`) names one release and isn't fetched.
- A toolchain file must name a `channel`; without one rustup uses the runner's default toolchain, which moves, so
  cigen refuses the file. The install step updates the channel, so the job builds with the release its hash covers
  even when the runner image already has an older one.
- Each channel is fetched once per `cigen hash`, with a 5-second timeout.
- If the fetch fails, the hash step prints a warning and uses a value no other run has, so the job runs: an unreachable
  dist server can only cost a rerun, never a false skip.
- Under the [planner](#the-planner), only the plan fetches. It hands each job the manifest each channel resolved to
  (`rust_channels_<job>` on GitHub, for a job that uses the rust module or needs one that does, `CIGEN_RUST_CHANNELS`
  in the job's `environment` on CircleCI), and the job hashes
  that, so a runner that can't reach the dist server still skips, and a release while the run waits doesn't change the
  job's hash. A channel the plan didn't hand it, the job resolves itself, with a warning.
- Before a job records its pass, `cigen check-toolchains` checks that the toolchain rustup installed is the one its hash
  covered: rustup keeps the start of the sha256 of each channel manifest it installs from
  (`$RUSTUP_HOME/update-hashes/<channel>-<host>`). If they differ (a mirror or CDN that lags, or a toolchain already on
  a self-hosted runner that `rustup update` didn't move), or rustup kept none, or a step removed or overwrote the record
  of what the job hashed, the job records nothing, with a warning, and runs again next time. Its own result doesn't
  change. On CircleCI, a job with `parallelism` records through a separate job, which checks each container's
  toolchains: if one container's differ or are missing, the job records nothing.
- `cigen explain` shows what each channel resolved to, under the inputs it hashed. It resolves the same way as
  `cigen hash`, so the two give the same hash.
- [`cigen replay`](/docs/replay/) resolves each channel as of each commit's date instead.
- `CIGEN_RUST_DIST_URL` points at a mirror with the same layout (tests use a `file://` directory).

Only the module's toolchain is resolved: a toolchain a step installs itself still hashes as words. Image tags are
resolved too; see [moving image tags](#moving-image-tags).

The [`node` module](/docs/modules/#the-node-module) resolves a loose Node version the same way on GitHub. A version
from `.nvmrc`, `.node-version`, `engines.node` or `version:` that names more than one release (`22`, `22.11`, `lts/*`,
`lts/jod`, `node`, or an npm range such as `>=20 <23`) is hashed as the newest release it takes in, read from
`https://nodejs.org/dist/index.json` (prereleases left out), so a new Node release that the version allows reruns the
job.

- An exact version (`22.12.0`) isn't fetched. A version cigen can't read (`lts/-1`, `stable`) is an error.
- If the index can't be fetched, the hash step warns and the job runs, as for Rust.
- A version no release satisfies runs the job with a warning, since setup-node couldn't install it.
- The job installs the release its hash names: the hash step writes it as an output, and `actions/setup-node` gets
  it as `node-version`. A planned job (`skip: planner`) hashes and installs the release the planner resolved, even if
  a newer one ships while the run waits. When the version couldn't be resolved, the job runs and setup-node gets the
  version as written, with `check-latest: true` so it doesn't settle for an older Node in the runner's tool cache, as
  it does in a job with no hash step. The output is named by the module's `path`, not its version, so a version changed
  in `.nvmrc` or `engines.node` without regenerating still installs the release the hash names. With a version file,
  setup-node gets `node-version-file` only when the output is empty, and always `check-latest: true`, since the file
  can hold a loose version by the time the job runs.
- `CIGEN_NODE_DIST_URL` points at a mirror with an `index.json` in the same format.
- On CircleCI, Node comes from the job's image, which must be tagged with an exact version the pin takes in
  (`cimg/node:22.12.0`); the image is in the hash, so a new tag reruns the job and Node isn't fetched.

The [`go` module](/docs/modules/#the-go-module) resolves a Go line (`go 1.23` in `go.mod`,
`1.23` in `.go-version`) the same way, as the newest stable release in `https://go.dev/dl/?mode=json&include=all`, and
setup-go installs that release. A release (`1.23.4`) isn't fetched, a failed fetch runs the job, and
`CIGEN_GO_RELEASES_URL` points at another copy of the list.

## Moving image tags

An image named by a tag (`rust:latest`, `postgres:17`, `cimg/base:current`) can move to a new image while the config
stays the same. So when cigen hashes a job, it asks each of the job's images' registries which digest the tag points
to now, and hashes the digest: a new image under the tag reruns the job. That covers the job's `image:`, a `github:`
block's `container` and `services`, a `circleci:` block's `docker` images, and the images of the
[`services` module](/docs/modules/). It also covers the image of each container a step starts with `docker run` or
`docker create` (`container run|create`, and `podman` or `nerdctl`), in its script, a `$( )` or a shell's `-c` text. `docker run` pulls a tag it doesn't have, so the hash covers the image whether or not a
`docker pull` comes first. Pulling, tagging and pushing alone start no container, so their tags aren't looked up.
An image that a `docker build` earlier in the same job tags (`docker build -t app . && docker run app make test`)
isn't looked up either: the container runs the build's output, and the build's context and Dockerfile are in the
hash already. Only a build that surely runs before the container counts. It stands at the script's top level, outside
any `if`, `case`, loop, function, group or subshell. It starts its list, and either ends the list under errexit (the
runner's `bash -e`) or comes straight before the run with `&&`. Its step has no `if:`, `continue-on-error` or
CircleCI `when:`. A build anywhere else may not run, so the run pulls the tag and cigen looks the tag up. So does a
build in another job, a build inside `$( )` or a shell's `-c` text, and a build after the run.

The tag may hold a variable cigen can't see the value of, as in `docker build -t "app:${SHA}" .` then
`docker run "app:${SHA}"`. The run counts as the build's when its image is written in the same
words, in the same script, as the tag the build gave. The build surely runs first, by the rule above, and the run
stands at the script's top level too, or straight after the build's `&&`, not in a subshell, a `$( )` or a pipeline.
Nothing between the two may give the variable another value
(`SHA=x`, `read SHA`, `export SHA=…`), and the step may set no variable in a way its text doesn't show (`source`,
`eval`, a function, `set -a`). Otherwise cigen can't see which image runs, and it refuses the step. Only plain `$NAME`
and `${NAME}` count: `${SHA:-x}` and `$(git rev-parse HEAD)` don't.

A name that `docker tag` gave an image is followed to the image it names. After
`docker tag example/ci:1.4 app:test`, a container started from `app:test` runs `example/ci:1.4`, so the hash covers
`example/ci:1.4`'s digest and the registry's `app:test` isn't looked up. A chain of tags is followed through, and a
tag of an image the job built follows the build. The tag counts by the same rule as a build. A tag that may not have
run first leaves the container running either image, so both are looked up.

- A step's image must be a whole reference cigen can see, and each of the run's options one it knows: an option it
  doesn't know may take the next word as its value or not, so cigen can't tell which word is the image. A variable in
  the reference (`ci:$TAG`) or an option it doesn't know is refused under `strict_inputs`, and runs the job every time
  without it. A variable that is one of the job's [command inputs](/docs/inputs/#command-inputs) with `name:` is the
  exception: `docker run "example/ci:base-${BASE_TAG}"` is filled in with what the command
  printed, and that image is looked up. The same goes for a build's `--build-arg "PARENT=${BASE_TAG}"`, which a
  Dockerfile's `FROM example/ci:base-${PARENT}` reads. The variable must be `$NAME` or `${NAME}`, and nothing in the job may set it
  again. That rules out a step's `env:`, an assignment in the step and an earlier step that writes `$GITHUB_ENV` or
  `$BASH_ENV`. A step that may set it without naming it rules it out too: `.`, `source`, `eval`, a shell function,
  `set -a`, or a builtin such as `export` given a computed name.
- `docker pull`, `docker push`, `docker tag` and `docker manifest inspect` accept a reference with a variable, as in
  `docker pull "example/ci:$TAG"`, since a registry names no file or script. The variable must
  stand in double quotes. A variable in any of their options (`--config "$DIR"`, `--platform "$P"`) is still refused,
  and so is an option cigen doesn't know. A pull or tag by a reference cigen can't see puts an image in the engine that
  the hash doesn't cover, and a test suite can run it through a library without naming any container tool. So after
  such a pull, the job keeps its hash only when everything that follows is another pull, push, tag or inspect, or an
  `echo`, `printf`, `true` or `:` with literal words. That goes for the rest of the step and for each later step,
  which must be a `run:` step in bash or sh. Anything else makes the job run every time (refused under
  `strict_inputs`). So does a `uses:` step or a module's step after the pull, a process started in the background,
  and an earlier action with a post step (`actions/checkout` and `actions/cache` aside), which runs at the end of
  the job. A reference made of command inputs, as above, is one cigen sees. A `run:` step after the pull with
  `trust_inputs` (an image it builds or runs is covered by the job's inputs) keeps the job's hash; the trust covers
  that step alone.
- A Docker build a step runs pulls each image its Dockerfile names in `FROM`, `COPY --from` and
  `RUN --mount=…,from=`, and those are looked up too. A name of an earlier stage (`FROM build AS test`) and `scratch`
  aren't images. A variable in the reference reads a global `ARG` (one before the first `FROM`): the literal value the
  build passes with `--build-arg`, or else the `ARG`'s literal default. Any other variable runs the job every time,
  and so does a Dockerfile from standard input (`-f -`). BuildKit's `# syntax=` frontend image, which parses the whole
  file, is looked up too; a `BUILDKIT_SYNTAX` build argument, which replaces it, runs the job every time.
- A named build context (`--build-context`, the action's `build-contexts`, compose's `additional_contexts`) replaces
  the `FROM` or `--from` of its name. A `docker-image://` context is looked up by digest. A folder in the project is
  hashed, and a Dockerfile that only copies literal paths from it narrows the hash to those paths, as
  [inputs](/docs/inputs/#derived-inputs) describes. A compose `additional_contexts` folder and any other kind (a
  Git URL, `target:`, `oci-layout://`) run the job every time, and so does `docker buildx bake`, whose targets are in
  bake files cigen doesn't read.
- A compose file's `image:` entries are looked up as well, and so are the `FROM` of each
  service's `build:`. Every file the command merges is read: the override file beside the default one, each `-f`, and
  `COMPOSE_FILE`. A file with `extends` or `include` runs the job every time. Compose pulls a service's `image:` even beside a `build:`, and builds only when the pull fails,
  so that tag is looked up unless the service's `pull_policy` (from the last file that sets one) is `build` or
  `never`. A tag its registry doesn't have
  runs the job every time: set `pull_policy: build` on a service whose image only the build makes.
- Not read: an image that a script the step runs starts. Pin it by digest.

- The lookup is a manifest `HEAD` request with a token, as the OCI distribution spec describes. Docker Hub, GitHub's
  container registry and other registries that follow the spec answer it for a public image without a login, and
  Docker Hub doesn't count it as a pull.
- A private image is looked up with the login the job pulls it with: the image's `credentials`
  (CircleCI's `auth`), read from the environment the hash step runs in. `$NAME` and `${NAME}` are read there, and so
  is GitHub's `${{ env.NAME }}`. Any other GitHub expression, such as `${{ secrets.NAME }}`, is passed to the hash
  step's `env` (and the planner's, for `secrets`, `vars` and `github`) under a name cigen derives from the expression,
  `CIGEN_LOGIN_<16 hex digits>`. It appears nowhere else in the workflow. A value that isn't one whole expression runs
  the job every time. An image with no login of its own takes Docker's, as `docker pull` would: the registry's entry
  in `config.json` (in `$DOCKER_CONFIG`, else `~/.docker`), or its credential helper. A login is never printed, and it
  goes only over https (or plain http to the machine itself), never to a redirect. A registry that refuses the login,
  or a login the hash step can't read, runs the job every time, and the warning says why.
- An image pinned by digest (`rust@sha256:<64 hex digits>`, or `rust:1.91@sha256:<64 hex digits>` with a tag) is
  exact. Docker pulls the digest whatever the tag says, so cigen hashes the reference as written and asks no registry. When a registry republishes the tag, as Docker Hub does in a routine base-image rebuild, the
  job still skips. Editing the digest or the tag reruns it. Any other `@` is an error, and the job runs every time.
- `docker.io`, `index.docker.io` and `registry.hub.docker.com` are Docker Hub, as Docker reads them
  (`docker.io/rust` is `library/rust`).
- Runner labels (`ubuntu-latest`) aren't images: a hosted runner's image isn't resolved. On CircleCI, a job that
  leaves `image` at its default (`ubuntu-latest`) runs in the `cimg/base` image cigen pins (`cimg/base:2026.11`); that
  tag isn't resolved either, only cigen's version, which names it, is in the hash. Set `image:` to pin the image
  yourself.
- Each reference is looked up once per `cigen hash`, with a 5-second timeout, over IPv4 first: a runner whose IPv6
  route drops traffic would otherwise spend the whole timeout on it. If IPv4 can't connect, the lookup tries again over
  any address.
- Only a `200` answer with a `Docker-Content-Digest` header gives a digest. If the lookup fails (no network, a
  missing tag, a rate limit, or a private image without a login), the hash step warns and the job runs every time,
  whatever digest a refusal names. Give a private image its login, or pin it by digest alone, to let its job skip.
- An image from `${{ matrix.<key> }}` is filled in from the job's own matrix entry, never a dependent's. Any other
  expression (`${{ vars.IMAGE }}`, `${{ inputs.image }}`) names a value cigen can't see, so the job runs every time,
  with a warning.
- An image from a CircleCI pipeline value (`postgres:<< pipeline.parameters.pg >>`) is filled in from the value the
  job uses, and the tag it names is resolved like any other, so a tag that moves under the same value reruns the job.
  A value the hash step wasn't given, or another kind of `<< >>` value, runs the job every time.
- The job pulls its image before its hash step asks the registry, so a tag that moves in the seconds between the two
  records a pass under the new image's digest for a run on the old one. Under [the planner](#the-planner) a tag that
  moves between the plan and the job gives the job a hash of its own: it runs, and records its pass under that hash.
  Pin the image by digest to close the window.
- `cigen explain` shows the digest each tag resolved to, under the inputs it hashed.
- [`cigen replay`](/docs/replay/) can't know a tag's past digests: by default a job with one runs on every commit (see
  [which number to expect](/docs/replay/#image-tags-which-number-to-expect)).
- `CIGEN_IMAGE_DIGESTS` points at a `file://` JSON object of reference to digest (`"*"` for any other reference) that
  stands in for every registry. Tests use it. It checks a tag-and-digest pin only against a digest it lists for the
  tag itself.

## Actions by tag or branch

> In 0.2.2 and earlier, a job's hash covers the action's name and ref as written, so a
> moved tag doesn't rerun it.

An action from another repository named by a tag or branch (`uses: actions/setup-node@v4`, `@main`) can start running
new code while the config stays the same: the tag moves to each release. So when cigen hashes a job, it asks the
action's server which commit the ref points to now, and hashes the commit: moving the tag to new code reruns the job,
and moving it back to code that passed skips again. That covers the job's steps, the steps of commands it uses, and the
steps of local composite actions (`uses: ./tools/setup`), however deep.

- An action pinned to a full 40-hex commit SHA is exact and isn't looked up. Any other ref is a tag or branch name to
  the server: a short SHA matches neither, so its job runs every time.
- The lookup is one git `ls-refs` request (protocol v2, the request `git ls-remote` sends) for each distinct
  `owner/repo@ref`, cached for the run of `cigen hash` or `cigen plan`, so a plan of a big workflow costs one request
  per action ref, not per job. It isn't an API call, so it doesn't use GitHub's API rate limit. An annotated tag counts
  as the commit it points to.
- The server is the run's own (`GITHUB_SERVER_URL`). On GitHub Enterprise Server, an action whose repository isn't on
  the instance comes from github.com through GitHub Connect. cigen asks github.com only when the instance, asked
  without a token, answers that it has no such repository (404). Any other answer (a refusal, an error or a timeout)
  leaves the ref unresolved, since the runner would use the instance's own copy, and so does a 404 to a request that
  carried the token: the instance may hold a private copy the token can't read. GitHub answers a request without
  credentials for a missing repository with a refusal (401), not a 404, so in practice an action reached through
  GitHub Connect never resolves: its jobs run every time, with a warning. Pin such actions by commit SHA to skip them.
- Each request has 2 seconds, and all of them together 10 seconds of request time (hashing files doesn't count): a
  slow or hung server makes the jobs that use its actions run, and never stalls the plan or fails the hash step. An
  answer over 1 MB is refused. cigen sends up to 8 requests at once, so a workflow with dozens of actions still
  resolves them all within the time. The order the answers arrive in never changes a hash.
- If the ref can't be resolved (no network, a missing tag or branch, a name that's both a tag and a branch, or a
  private repository), the hash step warns and the job runs every time, with a hash no other run has. A name that's
  both a tag and a branch is never guessed: GitHub doesn't document which one it runs. Pin such an action by commit.
- **Private and internal actions** need a token that can read the action's repository: set `CIGEN_ACTIONS_TOKEN` in the
  `env:` of the workflow's `github:` block, from a secret (`${{ secrets.ACTIONS_READ_TOKEN }}`), so it reaches the plan
  job and every other job. cigen sends it as basic auth to the run's own server only, and never sends `GITHUB_TOKEN`
  on its own: that token often can't read other repositories anyway. Without a token, a job that uses a private action
  runs every time, with a warning.
- Under [the planner](#the-planner), the plan looks refs up and hands each job the commits it hashed
  (`action_refs_<job>`, read as `CIGEN_ACTION_REFS`), so the job's own hash matches its plan's. The runner downloads
  the action when the job starts, after the plan, so the job's hash step, which runs after that download, asks the
  server again (the same request and limits). If a ref now points to another commit, or can't be checked, the job runs
  as usual but records no pass, with a warning naming the action and both commits, and runs again next time. That
  leaves a tag that moves away and back within the seconds between the job's start and its hash step, and, without the
  planner, one that moves within those seconds. Pin the action by commit SHA to close it.
- `uses: docker://alpine:3` in a step is an image: its tag is resolved like [an image tag](#moving-image-tags). So
  are a local Docker action's images: its `image: docker://`, and each image its Dockerfile
  builds on.
- A Docker action from another repository runs an image that can move while the action's commit stays: its
  `action.yml` may say `image: docker://alpine:3`, or name a Dockerfile that builds `FROM alpine:3`.
  So cigen reads the action's `action.yml` at the commit it hashed, and its Dockerfile if it names one, and resolves
  each image's tag the same way. A commit's files never change, so each is fetched once per run. The fetch goes to the
  run's own server first (`<server>/<owner>/<repo>/raw/<commit>/<path>`, with `CIGEN_ACTIONS_TOKEN`), then to
  `raw.githubusercontent.com`, within the same time limits as the ref lookups. A JavaScript or composite action needs
  no image lookup, and neither does an image pinned by digest. If a file can't be fetched or read, the job runs every
  time, with a warning: this applies to every action from another repository, pinned by commit or not, since cigen
  can't tell a Docker action without its `action.yml`.
- A composite action from another repository may use other actions in turn, by tags that move by themselves. cigen reads the `uses:` in its `action.yml` at the commit it hashed and resolves each ref the
  same way, down to 10 levels, so a nested tag that moves reruns the job. The plan hands the nested commits on, and
  the job checks them again when it starts. A nested `./path` runs from the calling workflow's workspace, not the
  action's repository, so cigen can't tie it to the action's commit: such a job runs every time, as it does for a
  nested `uses:` with an expression, a cycle, or anything cigen can't fetch or resolve.
- A composite action from another repository may also download what it runs when the job runs, and the action's
  commit doesn't pin that. So cigen reads each `run:` step in `sh` or `bash` in the `action.yml` it fetched, at any
  depth, and checks it for three kinds of download:
  - a download piped into a shell or an interpreter (`curl -fsSL https://example.com/install.sh | sh`), or written
    to a file the step then runs by the same name (`curl -o install.sh … && sh install.sh`, `./tool` after
    `curl -o tool …`);
  - a download by a program cigen doesn't model, given a URL (`helm pull https://example.com/chart.tgz`);
  - a package runner fetching whatever version the registry has (`pnpm dlx create-vite`, `uvx ruff`).

  Any of them makes the job run every time, and `cigen explain` names the action, the step and the line. This check
  covers only those downloads. The rest of the step isn't read, and neither is a JavaScript or Docker action's code:
  an action from another repository is trusted to do the same thing at the same commit.

  An input in a step (`uvx "ruff@${{ inputs.version }}"`) takes the value the calling step gives in `with:`, or else
  the input's `default`. It counts as pinned only when that value is written out and isn't `latest`, `*`, `stable` or
  empty. An expression, or an input with no default, counts as a download. An action that downloads at run time in
  any other way needs a pinned `version:` input, or `trust_inputs` on its `uses:` step.

- A job that calls a reusable workflow (`jobs.<id>.uses`) always runs, so its refs don't matter. The actions cigen's
  own steps and its modules' steps use are [pinned to commits](#the-actions-cigen-writes), so
  they need no lookup.
- `cigen explain` shows the commit each ref resolved to, under the inputs it hashed.
- [`cigen replay`](/docs/replay/) can't know where a ref pointed in the past: by default a job with one runs on every
  commit, and `--assume-fixed-images` treats refs as never changing.
- `CIGEN_ACTION_REFS_FILE` points at a `file://` JSON object of `owner/repo@ref` to commit (`"*"` for any other ref)
  that stands in for every server. Tests use it. It's honoured in real runs too, as is `CIGEN_ACTION_REFS` (the plan's
  hand-off): a workflow `env:` that sets either freezes the commit of every action it names, and those jobs keep
  skipping when their refs move. Don't set them outside tests. `CIGEN_ACTION_FILES` does the same for the actions'
  files: a `file://` JSON object of `owner/repo@commit` to an object of path to text (`"*"` for any other commit, by
  file name).

## Command inputs

A [command input](/docs/inputs/#command-inputs) is one more value that moves without a commit,
like a floating toolchain, an image tag or an action's tag: the job's hash covers the SHA-256 of what the command
prints, so a new output reruns the job, and the same output skips it.

- **Without the planner** (`skip: in_job` on GitHub), the job's hash step runs the command, after the checkout, in the
  job's own environment, its `env:` included.
- **Either way**, the job's hash step gives its later steps the hashed output under `name:`, through `$GITHUB_ENV` on
  GitHub and `$BASH_ENV` on CircleCI.
- **Under [the planner](#the-planner)**, the plan runs each distinct command and timeout once, however many jobs list
  it: in `cigen_plan` on GitHub, in the setup job on CircleCI, from the plan's checkout (sparse, if the planner's is).
  It hands each job what it printed (`command_outputs_<job>` on GitHub, `CIGEN_COMMAND_OUTPUTS` in the job's
  `environment` on CircleCI): the output's SHA-256 and length, and the output itself only for an input with `name:`. The
  job hashes that rather than running the command again, so its hash matches its plan's, and its `name:` variable holds
  the very value the plan hashed, even if the command would print something else by the time the job starts. When the
  plan's run failed, the job runs with a one-off hash and an empty variable, and doesn't run it again.
- **It runs in the plan job's environment**: the runner's, and the workflow's `github:` `env:`, never the job's own
  `env:`, which the plan doesn't see. A command that needs a token (`gh` needs `GH_TOKEN`) needs it in the workflow's
  `env:`. `cigen validate` warns (`command_reads_job_env`) when a planned job's command names a variable (`$NAME` or
  `${NAME}`) that only the job's `env:`, its `github:` `env:` or its `circleci:` `environment:` sets. It runs with the
  plan job's permissions, which hold `id-token: write` when the planner reads an [HTTP pass store](#an-http-pass-store)
  over OIDC; the store scopes that token to the run's ref, so a pull request can't write `main`'s passes. That's the
  trust the job's own steps already have, since both come from the repository's config. A command never runs in
  `cigen_gate`, which holds the write keys.
- **It costs time on every plan.** The plan runs the command before any job starts, every time, so its time is on the
  critical path of every run, up to its `timeout`. A command that calls the network makes its jobs run whenever the
  network or the API is slow or down: that can only cost a rerun, never a false skip.
- Only Linux and macOS runners: a command input on a job that runs on Windows is an error.
- `cigen explain` and `cigen hash` run each command locally, as CI would on the same machine and day. The plan's step
  summary lists each command it ran, with its exit status, its output's SHA-256 and length, and how long it took, never
  the output. A named output is still visible: it travels as text to the job, whose log shows it in the environment
  of the hash step and the steps after it ([inputs](/docs/inputs/#command-inputs)).
- [`cigen replay`](/docs/replay/) never runs a command, and can't know what one printed at a past commit: by default a
  job with a command input runs on every replayed commit, and `--assume-fixed-commands` treats the output as never
  changing.
- `CIGEN_COMMAND_OUTPUTS_FILE` points at a `file://` JSON object of command text to output (`"*"` for any other
  command) that stands in for running the commands. Tests use it. It's honoured in real runs too, as is
  `CIGEN_COMMAND_OUTPUTS` (the plan's hand-off): a workflow `env:` that sets either freezes every command's output, and
  those jobs go on skipping when the real output moves. Don't set them outside tests.

## The actions cigen writes

Every action cigen writes into a generated workflow (the checkout, the skip cache's restore and save, the `cigen-bin`
download, and the modules' `setup-node`, `pnpm/action-setup`, `setup-ruby`, `rust-cache`, `kache-action` and
`actions/cache` steps) is pinned to a full commit SHA, with its release tag in a comment:

```yaml
# generated: .github/workflows/ci.yml
- uses: actions/checkout@<commit> # v7.0.1
```

The same pins are in the local actions cigen writes under `.github/cigen/` (the skip actions, and the `java` module's
`java-restore` and `java-save`). A `uses:` you write in your own steps stays as you wrote it. Each cigen release carries the pins it was tested with,
so upgrading cigen updates them. A job's hash covers the pins its generated steps use (the checkout, and its modules'
actions). Every hash covers cigen's version too, so upgrading to a release reruns every job once, whichever pins it
moved. Between two builds of the same version (cigen built from source), a moved pin reruns only the jobs that use
it. The skip cache and the
`cigen-bin` download aren't in it: they decide whether the job's steps run, never what they do.

The pinned releases (checkout v7, cache v6, download-artifact v8, setup-node v7) run on Node.js 24, so they need
GitHub Actions runner 2.327.1 or newer. GitHub's hosted runners have it; a self-hosted runner older than that can't
run cigen's generated workflows. `download-artifact` v8 fails a download whose digest doesn't match, and v4 and later
artifacts can't be overwritten, which the `cigen-bin` artifact never is.

## Scheduled runs

A run started by `on: schedule` never skips: every job runs, and a pass records as usual. A nightly run is how a project
finds out that something outside its hash changed under it, such as a new nightly compiler, a yanked dependency or a
service image republished under the same tag. Pushes and pull requests after it skip as before. Under
[the planner](#the-planner), a scheduled run plans every job to run.

A CircleCI scheduled pipeline does the same: its setup job continues with every job, as
`skip_cache` does. CircleCI refuses a config that names a pipeline value its pipeline doesn't define, so the setup job
reads one value, chosen with the top-level `circleci: { scheduled_pipeline_signal: ... }`:

- `pipeline.trigger.type` (the default), which CircleCI Cloud defines for projects connected through the GitHub App,
  GitHub OAuth, GitHub Enterprise Server or Bitbucket.
- `pipeline.schedule.name`, for CircleCI Server.
- `none`, which reads no value, for a project connected through GitLab (below).

```yaml
# cigen.yml
provider: circleci
circleci:
  scheduled_pipeline_signal: pipeline.schedule.name
workflows:
  ci:
    jobs:
      test:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: make test
```

With the wrong choice, either CircleCI refuses to compile the config, so every pipeline fails, or it fills the value in
as empty, so scheduled pipelines skip as they did before. A workflow with
[`triggers: { schedules }`](/docs/configuration/#triggers) is worse off in the second case: no pipeline reads as
scheduled, so the workflow is never selected and silently never runs. Which one happens hasn't been checked against a
real CircleCI project yet, nor has either choice, only CircleCI's docs
([#277](https://github.com/DocSpring/cigen/issues/277)), so a release will confirm the default first. Until then, after
adding a schedule, check in CircleCI that its first pipeline ran the workflow.

A project connected through GitLab has no value that works: CircleCI's docs list neither `pipeline.trigger.type` nor
`pipeline.schedule.name` for GitLab, and only the deprecated `pipeline.trigger_source` would tell a schedule apart. Set
`scheduled_pipeline_signal: none` there, so the config compiles; its scheduled pipelines still skip jobs that passed,
like a push.

### When a scheduled pipeline's setup job fails

Nobody watches a scheduled pipeline as it runs, so a nightly whose setup job fails (the cigen download, a stale
generated file, the continuation call) stays quiet. `circleci: { setup_options: { on_fail } }`
adds `run` steps to the end of the setup job, which CircleCI runs only when one of its steps failed (`when: on_fail`).
With `scheduled_only: true`, each step first checks the pipeline's `scheduled_pipeline_signal` and stops on any other
pipeline:

```yaml
# cigen.yml
provider: circleci
circleci:
  setup_options:
    on_fail:
      scheduled_only: true
      steps:
        - run:
            name: Report the failed nightly
            command: scripts/notify_failure "Scheduled CI setup failed"
workflows:
  ci:
    jobs:
      test:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: make test
```

It takes only `run` steps, since CircleCI runs only those after a failure, and cigen sets their `when`. A step may set
`name`, `command`, `shell`, `environment`, `working_directory`, `no_output_timeout` and `background`. `scheduled_only`
needs a signal, so `scheduled_pipeline_signal: none` refuses it. A project that doesn't generate for CircleCI refuses
`on_fail`: GitHub's planner job has no equivalent, and a job with `if: failure()` that `needs` the jobs you watch
reports a failed run there.

## Merge queues

A [merge
queue](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/configuring-pull-request-merges/managing-a-merge-queue)
waits for the required checks of each merge group, and they report only if the workflow runs on `merge_group`. The
default `on:` includes it. If you write your own `on:`, add `merge_group: {}` beside `pull_request`, or the queue waits
forever. A workflow whose triggers have `paths` filters may not run for a merge group, so don't make its jobs required
checks.

Skipping works in a merge group as anywhere else, and never skips a job whose inputs changed. GitHub runs a merge group
on its own temporary branch (`gh-readonly-queue/main/pr-<number>-<sha>`), whose cache can read `main`'s passes and
nothing else. So:

- A job the pull request didn't change skips in the queue on `main`'s pass.
- A job the pull request changed runs on the pull request, and again in the queue: the queue can't see the pull
  request's pass, even for the same tree.
- With [the planner](#the-planner), it doesn't run a third time on `main` after the merge. When
  the queue merges a group, `main` moves to the very commit the group tested, and the planner reuses that run's
  passes. With the in-job flow, `main` can't see the queue's pass, so the job runs again there.

Replayed over one open-source project's history under a merge queue, the three runs cost 64.8% more job-minutes than
the project's own CI; reusing the merge group's passes on `main` turned that into 17.6% fewer.

### `main` after the queue

In a `skip: planner` workflow whose `on:` includes `merge_group`:

1. In the merge group, `cigen_gate` writes a `<job> <hash>` line for each job it records, and uploads the list as the
   artifact `cigen-passes-<run attempt>` (kept for one day). The gate fails if that upload fails, such as when another
   step in the run already took the name: it never hands on less than it recorded without saying so. `cigen validate`
   refuses an upload of your own named `cigen-passes-…`.
2. On a push to the default branch, `cigen_plan` asks the Actions API for runs of the same workflow file with event
   `merge_group` and the pushed commit as their head (`cigen plan --github-queue-run`). It checks every field itself
   rather than trusting the API's filters: event, commit, workflow path, this repository's id for the run and for its
   head (a fork's queue never counts), and a completed run that concluded `success`. The newest such run wins (the
   highest run id), with its last attempt's artifact, so after "Re-run failed jobs" the file covers the jobs the run
   kept from its first attempt. When two merge groups tested the same commit, the newest successful one counts even if
   a newer one failed: each job's line still has to hold exactly the hash `main` planned.
3. The plan downloads that artifact and skips each job whose line holds exactly the hash it planned for the job. The
   gate then records `main`'s pass for those jobs, so later pull requests and merge groups skip on it as usual.

A job the merge group skipped on `main`'s earlier pass isn't in the list, and skips on `main` on that same pass. A job
that saves its own record with its outputs (`artifacts:`) isn't in the list either: its outputs aren't readable from
`main`, so it runs there.

A job is in the list only when it reads nothing of the `github` context or the `GITHUB_*` variables but what is the
same in a merge group and in the push of the commit it tested: `sha`, `repository`, `repository_id`,
`repository_owner`, `repository_owner_id`, `workspace`, `run_id`, `run_number`, `run_attempt`, `server_url`,
`api_url`, `graphql_url`, `workflow` (its name), `job`, `action` and `token`, the `GITHUB_*` variable of each, and
`GITHUB_ACTIONS`, `GITHUB_OUTPUT`, `GITHUB_ENV`, `GITHUB_PATH`, `GITHUB_STEP_SUMMARY` and `GITHUB_STATE`. The same
goes for its workflow's `env` and `defaults` and for every job it needs, however far back. Anything else (the event,
the ref, `workflow_ref`, the actor, the whole context as `github`, `github.*` or `github['…']`,
`actions/github-script`, the event file by its path) may mean the job skipped work in the merge group that it does on
`main`: a step
`if: github.event_name == 'push'`, a deploy on `main`, a need's output that says which event it was. Such a job runs on
`main`. cigen reads the job's config (its steps, `env`, `if:` and the rest, modules' steps included, in any case) and
fails closed: a mention in a comment counts. So does the ref read through git: `actions/checkout` checks a push out on
a local branch named after it (`main`, and `gh-readonly-queue/main/pr-…` in a merge group), so `git branch`,
`git symbolic-ref`, `git name-rev`, `git status` (but `--porcelain` or `--short` without `--branch`),
`git rev-parse --abbrev-ref`, `git describe --all`, `git remote show`, `git config --list`, `.git/HEAD`,
`.git/config`, `.git/FETCH_HEAD` and `@{upstream}` all count, a command split over lines with `\` too. One exception: the condition with which a module's own step decides
whether to save a dependency cache (`node`, `rust`, `kache`, `playwright` and the rest test the branch and the event
there, and `kache` in the name of the environment that holds its write keys) is read without those tests, since it
never changes the job's result. So when `main` skips such a job on its
merge group's pass, its dependency cache isn't refreshed that time; the next run of it on `main` refreshes it. The same
test in a step you write still leaves the job out. Some reads cigen doesn't see, and such a job skips on `main` with the work
it does only there:

- git run through a shell variable, a function or an alias (`g=git; $g branch`, `git config alias.cb …`);
- a tool that reads the branch itself (`setuptools-scm`, `gh pr view`, a release tool);
- an action, a script file or a Makefile the job runs;
- a git command naming a branch that only one event's checkout fetched (`origin/main`).

A job whose action, script or tool does something only on one event should say so in its config, such as with an `if:`
on that step.

Every doubt fails open, and then the jobs run as they would without a queue: no run found, a run still in progress or
not successful, more than one page of runs (over 100 for one commit), an API error or refusal, a download that fails,
or a file that isn't `<job> <hash>` lines. A warning in the plan job says which.

The plan job needs `actions: read` to list runs and download another run's artifact. cigen gives it its own
`permissions` block: your workflow's block with `actions` raised to `read` (from `none` or unset; a `read-all` or
`write-all` block is kept as it is), or `contents: read` and `actions: read` when the workflow has none, which is all
the plan job's steps use (it checks out, looks up the cache and installs cigen from a public release). Your other jobs
keep the workflow's block.

## The rules

These behaviours are covered by end-to-end tests that run generated workflows in a GitHub Actions simulator:

- An unchanged tree skips.
- A changed input, or a changed job definition, runs.
- A job that needs a job without `inputs`, directly or through other jobs, runs on every commit.
- A job with `always_run: true` runs on every commit and records no pass, while a job that needs it still skips.
- A failed job records no pass, so the next run tries again.
- A job whose `if:` runs it whatever its needs did (`always()`, `!cancelled()`, `failure()`) records no pass when a
  job it needs failed, was cancelled or was skipped after a failure: it passed on a broken job's output, so the next
  run does its work again. A `failure()` job that recorded would skip its steps the next time the same failure came.
  A job checks only its direct needs' results, so when another job whose `if:` decides for itself is among the jobs it
  waits for (and could have succeeded after a failure behind it), it never records its pass in the job.
- A pull request reuses passes recorded on `main`, but `main` can't reuse a pull request's.
- A merge group runs, reuses passes recorded on `main`, and records its own where no other run reads them.
- With the planner, the push to `main` of a commit a merge group tested skips the jobs that group passed with the same
  hash, and records them; any other commit, hash or doubt runs them.
- A pass expires after 7 days without use.
- A scheduled run runs every job, even one that passed with the same hash.
- A new release of a job's floating Rust channel, or of the Node its loose version takes in, reruns it.
- A job whose config changed since its workflow was generated runs, records no pass a later run uses, and warns. A job whose definition didn't change still skips.

## A workflow older than its config

The generated workflow is committed beside `.cigen/`, and someone may change the config without running
`cigen generate`. That includes a data file a [`.star` script](/docs/starlark/) reads. The workflow then runs each job
as it was generated, while `cigen hash` reads the config as it is now.

`cigen generate` writes each job's definition digest into the workflow
(`--definition-digest` on its hash step, and `@<digest>` in the planner's job list). It covers what the job's hash
reads from the config: the job's definition, its workflow's settings, and the commands, services and provider blocks
it uses. It also covers the digests of the jobs it needs, so a job that needs a stale job is stale too: it ran against
its need's old commands. The planner, the job itself, and CircleCI's setup job each compute it again. When it differs, the job's hash is a value used once: the job
runs, and its pass matches no later run. A warning names the job and says to run `cigen generate`. On GitHub it shows
as an annotation on the run, and on CircleCI it's in the setup job's output. Other jobs, whose definitions didn't
change, skip as usual.

- Upgrading cigen changes every job's hash, as it always has (the hash covers cigen's version). The digests change
  only where the new version reads a job's config differently.
- An edit to the generated workflow alone, with `.cigen/` unchanged, isn't seen. Run
  [`cigen generate --check`](/docs/cli/#checking-the-files) in CI or a pre-commit hook to catch it. On CircleCI,
  `setup_options: { self_check: { enabled: true } }` runs `cigen generate --check --fast` in the setup job and fails it
  when any generated file differs: the setup config, the continued `main.yml`, `ungated.yml`, the plan graph, and
  another provider's files. The log shows a diff
  of each stale file. A check that can't run, such as one whose config no longer loads, fails the job too. With
  `commit_on_diff: true` it regenerates, commits the files `cigen generate` changed and pushes before it fails. It
  stages only those files, so a file another step left in the checkout is never committed, and the log lists what the
  commit holds.

## Artifacts between jobs

A job that skips its steps uploads no artifacts. Under `skip: in_job` each job checks its own pass, so a job that passed
before skips its steps even when a job that needs it runs, and that job's `actions/download-artifact` finds nothing.
Under [`skip: planner`](#the-planner) the planner runs every job a running job needs (through a job it leaves out for an
`if:` of its own, such as `always()`), so a job that downloads the artifacts of a job the planner plans gets them. A job
the planner leaves out (a GitHub matrix from an expression, a self-hosted Windows runner, an `if: always()`: `cigen plan` says why)
checks its own pass in the job, as under `skip: in_job`. Each entry of a GitHub matrix it plans checks its own pass only
when no job that downloads from it runs, so it uploads for each one that does. A cigen
[`matrix:`](/docs/jobs/#matrix) has none of this, since the planner plans each of its instances as a job.
`cigen generate` warns about each job with an `actions/download-artifact` step and each job it needs, directly or
through other jobs, that checks its own pass in the job:

```text
Plugin diagnostic: [GITHUB_ARTIFACT_FROM_SKIPPING_JOB] job `test` downloads artifacts (`actions/download-artifact`), but `build`, which it needs, checks its own pass in the job and uploads nothing when it skips its steps; let the planner plan `build` (`skip: planner`, and see `cigen plan` for why it leaves a job out), so it runs `build` whenever `test` runs
```

It's a warning, not an error: a job can download an artifact it doesn't depend on. A download that names a fixed
artifact, with no `if:` and no `continue-on-error`, fails when the artifact is missing, so a job that passes with it
got the artifact. On GitHub, any other download (`continue-on-error`, an `if:`, a `pattern` or no `name`, a name
that's an expression, another run's artifacts) may pass on nothing, and so may a job with a step cigen expands (a
command, a `parallel:` group), whose downloads it doesn't check here. For a job with one, each job it waits for that
checks its own pass in the job and may upload artifacts (any action but a few that never upload, such as
`actions/checkout`, or a command) says whether it ran its steps, in a `cigen_ran` output, and the downloader records its
pass only when each one ran: otherwise it ran on an empty download and must run again. Under the planner, the gate
reads every job the downloader waits for. A downloader that checks its own pass in the job reads only the jobs it
needs directly, through GitHub's `needs`. One behind such a job it can't read (a GitHub `strategy.matrix`, whose
instances share one set of outputs, or one it reaches only through another job) never records, and runs on every push.
Let the planner plan the job it downloads from, or name it in `needs`.

### Handing outputs on with `artifacts:`

Under the planner on GitHub Actions, a job lists the files the jobs that need it use in
`artifacts:`, and cigen hands them on, so a job that needs it can run while it skips:

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    skip: planner
    jobs:
      build:
        inputs: ['src/**']
        artifacts:
          - path: dist
        steps:
          - run: make dist
      test:
        needs: [build]
        inputs: ['tests/**']
        steps:
          - run: make test
```

When `build` passes, it packs `dist` into a tar, uploads it as the run artifact `cigen-outputs-build`, and saves the same
tar as its pass in the Actions cache (`cigen/1/0/build/<hash>/<run id>-<attempt>`: keys can't be overwritten, so each
run saves its own, and the planner takes the newest). `test` unpacks it after its checkout and before its own steps:
from the run's artifact when `build` ran, or from the cache entry the plan found when the plan skipped `build`. So a
change to `tests/` alone runs `test` and skips `build`, and `cigen plan` says why: "`test` restores its `artifacts:`
from that pass". A re-run of failed jobs takes the artifact from the attempt `build` ran in, as
`actions/download-artifact` does within a run, for as long as the artifact is kept (one day): a re-run of failed jobs
later than that needs "Re-run all jobs".

- **Missing outputs fail the job, never run it on nothing.** `test` fails with the cause and the fix when the tar or an
  output in it is missing. The plan looks the entry up when the run starts and `test` restores it later, so an entry
  GitHub evicted in between (unused for 7 days, or past the repository's cache limit) is the expected cause, not a bug:
  "Re-run all jobs" runs `build` again and saves a fresh entry, as does a manual run with `cigen_force`. An artifact
  that's gone (deleted, or past its one day) fails the same way. So does a tar cut short: the
  tar ends with a list of what `build` packed, and `test` checks it before unpacking anything.
- **Only files git doesn't track are handed on.** A file the commit tracks under `dist` comes from each job's own
  checkout, never from the tar: it can change without changing `build`'s hash, so an earlier commit's copy would be
  stale. `test` never overwrites a file its checkout has. Before unpacking, it deletes the files git doesn't track
  under each output, so on a runner that keeps its workspace (`clean: false`) an earlier job's copy never stands in
  for the one handed on. It refuses to unpack where its checkout has a symlink at or above an output, which could
  lead the tar outside the checkout.
- **The producer checks its outputs before it passes.** `build` fails when its steps made no file at a path it lists
  that git doesn't track (nothing there, only empty directories, or only files the commit tracks), when an output is,
  is under or holds a symlink (unpacked, a link could write outside the workspace), when it holds a git repository of
  its own (its `.git` would come along), when it is, is in or holds a git submodule (another repository's files), or when tar fails on a file.
- **Only when nothing else crosses the edge.** `build` skips while `test` runs only when `test`, and every job
  downstream of it, takes nothing else from `build` or from a job only `build` keeps running: no `needs.build` read
  (outputs or `result`, in an `if:` too), no artifact download, no cache restore that could find what it saves. These
  are the [`after`](/docs/jobs/#after) checks. Otherwise `build` runs whenever `test` does, and `test` still gets the
  outputs.
- **Only the files come back, from the pass that saved them.** When `build` skips, `test` gets the files `build` made
  in the run that recorded its pass, an earlier commit with the same hash. Anything else `build` did isn't redone: an
  image it pushed per commit, a deploy, or a commit SHA or build time it stamped into `dist` is the earlier run's. Keep
  such steps in a job without `artifacts:`, or stamp in the job that uses the outputs.
- **Every trigger hands them on.** The artifact is uploaded on every trigger, so a run that may not write the cache
  (`issue_comment`, `workflow_run`, ...) still hands its outputs on; it records no pass, as always.
- **Workflow size.** The unpack and pack steps run scripts `cigen generate` writes beside the workflows
  (`.github/cigen/outputs-unpack.bash`, `outputs-pack.bash`), so each is one line in the workflow. On a GitHub runner,
  a job gets each producer's outputs with one step, `Get build's outputs`. That step uses a local action
  `cigen generate` writes, `.github/cigen/outputs-get`, which clears, downloads, restores and unpacks. The job checks
  these files' SHA-256 after its checkout, with cigen's other files (above), and a file that is missing or was edited
  by hand fails the job there. A job in a container, or one whose checkout may move cigen's files (above), carries the
  steps inline. So does a Windows or macOS job, whose unpack differs from Linux's.
- **Size.** The tar counts against the repository's Actions cache limit (10 GB unless raised; past it GitHub evicts the
  least recently used entries) and its artifact storage. The artifact is kept for one day, which is enough within a
  run.

The paths are plain paths inside the checkout, relative to its root, with no glob; `~/`, absolute paths, `..`, `.`
or empty parts, `.git`, a leading `:` (git's pathspec magic) and a step's own upload named `cigen-outputs-...` are refused. The producer runs on a Linux runner, not in a container: its cache entry must match the planner's lookup,
which a container without zstd wouldn't.

A job that takes the outputs runs outside a container, on a Linux runner or a GitHub-hosted Windows or macOS one
(`windows-latest`, `macos-15` and the like). A Windows job restores the Linux entry with
`enableCrossOsArchive`. There the tar lands three folders above the workspace (`D:\.cache`), and the job reads it from
that folder. A macOS job unpacks with `gtar`, because its `tar` is bsdtar. Both read the entry only from a producer on
a GitHub-hosted Linux runner (`ubuntu-latest`, `ubuntu-24.04`, `ubuntu-24.04-arm`). A producer anywhere else
(self-hosted, a runner group, a runner chosen by an expression) saves the entry from another folder layout, so the tar
would land in the wrong folder. For such a pair, `build` runs whenever the Windows or macOS job runs, the job takes
`build`'s run artifact, and `cigen generate` warns. If the tar is still missing at run time, the job fails with "its
cache entry is gone" and names that cause.

A job in a container gets no outputs. So does a self-hosted Windows or macOS job, or one whose `if:` decides for
itself. The producer then runs whenever that job runs. `cigen generate` warns about each such job
(`GITHUB_ARTIFACTS_HANDED_TO_NO_JOB`), as it does about a producer that can't save its outputs.
`artifacts:` on a matrix job, with `retention`, or in a config with a [`pass_store`](#an-http-pass-store) is refused for
now. Two jobs whose outputs overlap (`dist` and `dist/api`) are refused for a job that needs both:
the second would replace the first's files. The local `cigen plan` and `cigen replay` read the same restored edges as the generated planner: the producer looks up its key and can skip while a job that restores its outputs runs.

On CircleCI, `artifacts:` works the same way. After its own steps, `build` checks and packs its
outputs with the same checks as on GitHub, and persists the tar to the workspace. It does this before it marks
itself passed, so a missing output fails `cigen_gate` too. When it records its pass, it also
saves the tar in a cache entry of its own (`cigen-outputs-v1-build-<hash>-branch:<branch>:<epoch>`) just before the
pass, so a pass is never saved without its outputs. A fork build or a tag pipeline saves neither. When `build` runs,
`test` attaches the workspace after its checkout, then unpacks and checks the outputs before its own steps. When the
plan skips `build` on its pass, `test` restores the entry `build` saved with that pass, from this branch or the default
branch. If the entry has expired, `test` fails and says how to rerun `build`: set the pipeline parameter `skip_cache`
to `true`, or push a commit with a commit flag whose effect is `rerun`. A tar cut short fails `test` the same way. Both
jobs must run in a Docker
image on CircleCI's cloud, with bash and GNU tar in it. A step checks for both and names the fix when one is missing. A
job on a self-hosted runner, or on a machine, macOS or Windows executor, neither hands on nor receives outputs. Nor does
a producer with `parallelism`, or a job that reaches the producer through an approval job. `cigen generate` warns about
each (`CIRCLECI_ARTIFACTS_HANDED_TO_NO_JOB`), and `build` runs whenever such a job runs.

## Jobs without inputs

A job without `inputs` has nothing to hash, so it runs on every commit. That suits a deploy or a notification, and
it's easy to miss for a job added to a workflow whose other jobs skip. `cigen validate` warns about a job
without `inputs` when other jobs in its workflow have them and don't set `always_run` (code `job_without_inputs` in
`--format json`):

```text
warning: job `notify` has no `inputs`, so it runs on every commit, while the other 2 jobs in workflow `ci` skip when their inputs haven't changed. To let it skip, give it `inputs`: the files its steps read. If it should run every time (a deploy, a notification), set `skip: false` on it to say so.
```

`skip: false` says the job runs every time on purpose, and changes nothing that's generated. A
template can set it too. On a job with `inputs` it's refused: use [`always_run: true`](/docs/jobs/#always_run) to run such a job on every
push. The `cigen_install` job, a CircleCI approval job, a GitHub job that calls a reusable workflow, and a job that
waits for others whatever their result (`after_all: finished`) never get the warning.

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    jobs:
      test:
        inputs: ['src/**']
        steps:
          - run: ./scripts/test.sh
      notify:
        needs: [test]
        skip: false
        steps:
          - run: ./scripts/notify.sh
```

## Jobs that need a job without inputs

A job without `inputs` runs on every commit, and what it builds can change each time: cigen can't tell. So a job that
needs it, directly or through other jobs, never skips either, in the job or under the planner, however its own `inputs`
look. `cigen plan` names the job without inputs, and `cigen replay` gives the reason "a job it needs always runs". Give
the needed job `inputs` to let both skip. `cigen generate` warns once for each such job, with how
many jobs it keeps from skipping (code `no_inputs_need` in `--format json`):

```text
warning: job `package` has no inputs, so it runs on every commit, and the 4 jobs that need it (directly or through other jobs) always run too; give it `inputs` to let them skip
```

A need on the [`cigen_install`](#installing-cigen-on-the-runner) job doesn't count: it only builds the cigen the other
jobs run. Nor does a CircleCI approval job (`type: approval`): it has no steps and
hands nothing on, so a job after it skips when the jobs before the approval can.

A job with [`always_run: true`](/docs/jobs/#always_run) and `inputs` doesn't count either: it runs on every commit,
but it still has a hash, and what it makes is assumed to follow from it, as for any job that runs.

## Jobs that make planned jobs run

The other way round, a job that always runs under the planner (no `inputs`, an `if:` of its own such as `always()`, a
Windows runner: `cigen plan` says why) makes every planned job it `needs` run with it, since it may use what they made.
A required gate kept from before the conversion, which `needs` every job and checks their results
(`re-actors/alls-green` over `toJSON(needs)`), turns all skipping off without failing anything. `cigen validate`
warns about each such job, naming the planned jobs it makes run and taking out those it reads outputs from or downloads
artifacts of (code `needs_force_runs` in `--format json`):

```text
warning: job `required` runs on every commit (its `if` calls `failure()`, `always()` or `cancelled()`, so it decides itself when it runs) and `needs` `build` and `test`, so they run on every commit too and never skip: the planner runs every job a running job needs. `required` reads every need's results and outputs (`toJSON(needs)`, `needs.*`), so `after` can't hold `build` and `test`: if it only checks that they passed, as a required gate with `re-actors/alls-green` does, drop `required` and make `cigen_gate` the required check, which fails when a job failed or didn't run when it should have.
```

A job that takes nothing cigen knows of from them is told to list them in its [`after`](/docs/jobs/#after) instead:
GitHub still waits for them, and the planner may skip them while it runs. If it does take files they make, the warning
says to declare those as the needs' [`artifacts`](#handing-outputs-on-with-artifacts). A gate that reads every need's results can't have them in
`after`, which refuses that read, so drop it and [require `cigen_gate`](#the-planner) in its place. `cigen explain` on
a planned job names the jobs that make it run on every commit. A job that runs only when something failed (`failure()`)
makes nothing run on a green run, and gets no warning.

CircleCI's plan works the same way: it keeps every job a staying job requires. A job that always
runs there, such as a status job with `skip: false`, and lists a job with `inputs` in `needs` keeps that job running on
every pipeline, even when it found a pass. `cigen validate` gives the same warning when the job takes nothing cigen
knows of from the need. It suggests `after` if the job takes nothing, and the need's `artifacts` if the job takes files
the need makes: cigen restores those when the need skips. A need counts as used when the job restores the need's
`artifacts`. An approval job gets no warning, and nor does a job with a `restore_cache` or `attach_workspace` step of
its own: cigen can't tell what such a step reads, and `after` would leave the job on what an
earlier pipeline saved. A step in one of your `commands` that the job calls counts too, however deep the call.

## Jobs that can never skip

Some jobs have `inputs` but never skip. cigen gives no skip flow to a job that needs a job that always runs, or to one
with a step cigen refuses (a directory it can't place, a script it can't read all of). Under `strict_inputs` (the
default) such a step is an error in `generate` and `validate`:
[trust it or set it aside](/docs/inputs/#trusting-a-step), and the job can skip. And a job whose hash holds something
cigen can't hash gets a hash used once, so no pass ever matches it: a file a manifest names that git doesn't track, or a
step cigen refuses only once the job is hashed (a symbolic link added after you generate). `cigen explain <job>` says
why for one job. `cigen validate` warns for each such job, with the same reason and what to change (code
`job_never_skips` in `--format json`):

```text
warning: job `moves` never skips: a step uses a directory cigen can't place (a variable, an expression, a glob, a path outside the project, or a change of directory it doesn't follow). To fix: change into a literal directory (`cd api`, `working-directory: api`), or set `always_run: true` if the job should run every time
```

The warning names every value used once in a job's hash. A job whose hash holds one only through a job it needs names
that job instead (it needs `api`, whose hash holds a value used once), whose own warning says what to fix. A
[`matrix:` job](/docs/jobs/#matrix) is judged instance by instance: when only some of its instances can't place a
directory, the warning names them, and the others still skip. A job
without `inputs`, one with `always_run: true` and the `cigen_install` job never skip by design, and get no warning.
`cigen replay` counts each such job as always running, with the reason, in `always_runs_because`, in every mode (a job
on an image or action tag too, under `--assume-fixed-images` or `--no-resolve`).

## Limits today

- **cigen sees only `actions/download-artifact`.** A job that fetches another job's artifacts some other way (a
  script that runs `gh run download`, an API call) gets no [warning](#artifacts-between-jobs) under `skip: in_job`,
  and finds nothing when that job skipped its steps. Use `skip: planner` for such a workflow. The same goes for a
  download through another action (a composite or third-party one). An upload in a script (the artifact toolkit) goes
  unseen too, so a job that downloads from it may record its pass when that job uploaded nothing.
- **A CircleCI job on Windows never skips**. CircleCI hashes every job in its Linux setup job,
  where the checkout has LF text, while a Windows job checks out CRLF, so a change that only changes line endings there
  (a `.gitattributes` `eol` rule) wouldn't change the hash. A job whose `circleci:` block names a Windows executor (a
  `windows.*` `resource_class`, a `machine` image for Windows, the `circleci/windows` orb's executors, or one of the
  config's `executors:` that does) gets no skip flow, and neither does a job that needs it. So does a pipeline parameter
  (`<< … >>`) in its executor, `resource_class` or `machine` image, since it may be Windows. `cigen generate` warns
  about each (code `circleci_windows_executor`). Another orb's executors and a self-hosted runner's resource class
  (`namespace/name`) count as Linux, so a Windows machine behind one of them can still skip on a line-ending change. On
  GitHub, a Windows job hashes its own checkout and skips.
- **A skipped job still starts, without the planner.** By default, skipping happens step by step inside a running job,
  so it still takes a runner and a checkout. [`skip: planner`](#the-planner) avoids that, at the cost of one small job
  on the critical path (checkout, install and hashing) before any job starts.
- **A skip reflects a floating toolchain as it was when the planner ran.** A planned job hashes the Rust manifest and
  the Node release its plan resolved, so a release while the run waits doesn't change its hash. If a Rust release
  ships before the job installs its toolchain, the job tests the new one, records nothing (the toolchain check), and the
  next plan, which sees the new release, runs it again.
- **A matrix job always runs under the planner.** A job that runs GitHub's own matrix has one plan output, but each of
  its entries has its own hash, so the planner leaves it out and each entry checks its own pass in the job.
- **The install step needs its version's release.** It downloads the release whose version generated the workflow
  (v0.2.0 is the first with the archives it expects), so a workflow generated by an unreleased build fails at that step
  until its version is released.
- **In 0.2.0 and 0.2.1, a container job fails at "Compute source hash" on many images.** Its hash step has no
  `shell:`, so unless the workflow sets `defaults.run.shell` it runs `set -euo pipefail` under the image's `sh`, and a
  dash older than Debian's 0.5.12-7 (images based on Debian bookworm or Ubuntu 22.04 or 24.04, such as `node:20`,
  `ruby:3.3` or `ubuntu:24.04`) stops with `set: Illegal option -o pipefail` before the job runs anything. Images on
  Debian trixie (`rust:latest`), alpine and images whose `sh` is bash work. 0.2.2 fixes it: the step is POSIX `sh`
  ([#345](https://github.com/DocSpring/cigen/issues/345)).
- **Inputs are case-sensitive, and some runners aren't.** A Windows or macOS build opens `README.MD` when git has
  `README.md`, so an input spelled in another case would match nothing while the build reads the file, and the job
  would skip when it changed. cigen refuses such an input, naming git's spelling, and warns about files that differ only
  in case. See [letter case](/docs/inputs/#letter-case).
- **Cache limits.** Markers live in the GitHub Actions cache, so they inherit its rules: scoped by branch, evicted after
  7 days unused or sooner once the repository's cache passes its size limit (10 GB by default, oldest first), one lookup
  per job. Under a merge queue, a changed job runs on the pull request and in the queue, and with the in-job flow on
  `main` too (see [merge queues](#merge-queues)).
- **Untrusted code can write to the cache.** Passes in the GitHub Actions cache are only as safe as every workflow in
  the repository, cigen's or not. A workflow that runs a pull request's code under `pull_request_target`,
  `issue_comment` or `workflow_run` runs it in the default branch's cache scope, and that code can save to the cache
  directly (publicly described as GitHub Actions cache poisoning), including a pass key `main` would skip on. cigen's
  own steps never save under those triggers, but they can't stop other code. If any workflow does that, keep passes in
  an [HTTP pass store](#an-http-pass-store) or an [S3 or R2 bucket](#an-s3-or-r2-bucket) with `skip: planner`:
  its server refuses passes from those triggers, and only a trusted push holds the bucket's write key. cigen
  only sees its own workflows: `cigen generate` warns when one of them has such a trigger and a job checks out the pull
  request's code (an `actions/checkout` or `checkout:` `ref` naming `github.event.pull_request.head.*`,
  `github.event.pull_request.merge_commit_sha`, `github.head_ref`, `github.event.workflow_run.head_sha` or
  `head_branch`, or a `refs/pull/` or `pull/` ref) while any job keeps its passes in the cache. It doesn't see a `run:`
  step that checks the code out itself (`gh pr checkout`, `git fetch origin pull/<n>/head`), or a workflow of cigen's
  that another workflow calls (`workflow_call`) from one of those triggers.
- **Without a lockfile, a dependency's new release changes no hash.** The package manager then picks the dependencies'
  versions when the job runs, the newest the manifest allows, so a job that passed keeps skipping while the packages it
  would now install differ. A Rust library without `Cargo.lock` is the common case. `cigen validate` names each
  module's missing lockfile and the jobs that use it (code `lockfile_missing`), and `cigen explain` notes it beside the
  lockfile's input line (from 0.3.0). Commit the lockfile, or rely on a [scheduled run](#scheduled-runs),
  which runs every job.
- **Forcing a rerun** means deleting the job's cache entries, such as with
  `gh cache delete --all` or by key prefix `job-skip-`.
- **Under `act`**, the restore step is turned off, so every job runs. With a pass store, the
  planner doesn't read it and the gate records nothing in it (`cigen plan --github-decide` and `cigen record` check
  `ACT`, in any case, and the gate's record step has `env.ACT != 'true'`): a pass from a local run, with that machine's
  tools and secrets, would skip the job in CI.
- **Floating channels need the network.** The hash step fetches a floating Rust channel's checksum from
  `static.rust-lang.org`, Node's release index from `nodejs.org`, and the commits of actions by tag or branch from the
  action's server. Without access to them, every job that uses one runs. Under the planner only the plan job needs that
  access; without the planner, point `CIGEN_RUST_DIST_URL` at a mirror the jobs can reach.

## On CircleCI

> From 0.2.1. In 0.2.0, the generated setup job can't run end to end, so CircleCI jobs don't skip: generate with 0.2.1
> or later.

CircleCI can't skip a job from inside it, so the decision is made before the jobs exist, in a setup workflow:

1. The setup job (on `cimg/base`) installs the cigen release that generated the config, then hashes every job with
   `inputs` using `cigen plan --hash-dir`.
2. For each job it looks up a pass marker with `restore_cache`, keyed
   `cigen-pass-v2-<job>-{{ checksum <hash file> }}-branch:<branch>:`, first for its own branch and then for `main`.
3. `cigen plan --circleci-continue` writes `.circleci/main.yml` without the jobs that already passed, and the
   `circleci/continuation` orb continues the pipeline with it. A marker counts only if it holds the job's current hash.
   A passed job stays when a job that needs it runs.
4. Each job with `inputs` hashes itself before its steps, and after they all pass saves its marker, a copy of its hash,
   under that hash. A job with `parallelism` leaves that to its recorder job, `cigen_record_<job>`, which requires it,
   so it runs only when every container passed. The recorder checks out, hashes the job as the setup job does, in the
   setup job's image, and saves the marker. `cigen plan` leaves a recorder out with its job, and `cigen_gate` doesn't
   check it: a recorder that fails leaves no marker, so the job runs next time.

`cigen_gate` requires every job with any finished status, so it runs even when one fails, and passes only if every job
it checks left a marker in the workspace. Make it the one required check: skipped jobs don't appear at all on CircleCI.

```yaml
# generated: .circleci/main.yml
workflows:
  ci:
    jobs:
      - build
      - test:
          requires: [build]
      - cigen_gate:
          requires:
            - build: terminal
            - test: terminal
```

What to know:

- **Forcing a rerun:** trigger a pipeline with the `skip_cache` parameter set to `true`. The continued config declares
  it too, so a job reads it as `<< pipeline.parameters.skip_cache >>`, and a job that starts the
  pipeline again can pass it on. `circleci: { parameters }` mustn't declare it.
- **Which passes count:** a pipeline reuses passes recorded on its own branch and on `main`, as GitHub's cache scopes
  allow, and never another branch's. A job can behave differently on another branch (`$CIRCLE_BRANCH`,
  `<< pipeline.git.branch >>`, a context only `main` may use), so a pass there says nothing about this one. A job whose contexts depend on the pipeline (unreleased, on main) hashes the contexts it was given, so it reuses `main`'s pass only when it gets the same ones, unless they're trusted ([contexts for some pipelines](/docs/providers/#contexts-for-some-pipelines)). The default
  branch is `main` unless the top-level [`default_branch`](/docs/configuration/#the-default-branch) names another.
- **Letting `main` reuse a branch's pass**: with
  `circleci: { trust_branch_passes: "<why every branch is trusted>" }`, a pipeline on `main` also reuses a pass recorded
  on any branch for the same hash, such as the merge commit of a pull request whose head already passed. A changed
  input still runs the job, and another branch still reuses only its own passes and `main`'s. The setting means trusting
  every branch's code with `main`'s skips. A job that behaves differently on a branch (`$CIRCLE_BRANCH`, a context only
  `main` may use) skips on `main` on the branch's pass, and code pushed to any branch can record a pass that `main` then
  trusts. Turn it on only in a private repository where everyone who can push is trusted, and write that reason as its
  value. It's off by default. GitHub Actions refuses it (a run on the default branch can't read a branch's cache), and
  so does a `pass_store`, which decides itself which passes a pipeline may reuse.
- **Fork builds** reuse `main`'s passes and never record their own.
- **Anyone who can push** can still write a pass that `main` will trust: CircleCI's cache is shared by every branch, so
  a branch whose config saves a cache under `main`'s key isn't stopped. [An HTTP pass
  store](#an-http-pass-store-on-circleci) closes this.
- **Rerunning a parallel job** with CircleCI's "Rerun failed tests" (or rerunning the workflow from failed) records its
  pass once the rerun passes, the same as any retry on the commit: the pass says the job's tests passed at those inputs.
- **A job that uses pipeline values** (`<< pipeline.parameters.suite >>`, `<< pipeline.git.branch >>`) anywhere in its
  definition (its steps and their `when` conditions, a command it runs, its environment, its image or a service's
  image, its `circleci:` block) skips per value: each value it uses goes into its hash, so a pass with one value never
  skips a run with another. A job that needs it reruns when the value changes too. Each instance of a `matrix:` job
  hashes the values every instance uses, so an instance reruns when only another instance's value changes. A value over
  about 128 KiB is too long to pass on the command line: the job fails loudly rather than skipping.
- **Some jobs always run,** and so does every job that needs one, since it may use what that job made: a job that uses
  `<< pipeline.id >>` or `<< pipeline.number >>` (they differ in every pipeline), a job where a pipeline value picks the
  step or executor to use (`executor: << pipeline.parameters.executor >>`) or is passed to a command or orb step as a
  parameter (which the command may use as a step name; a `run:` command using one is hashed as usual) or is the
  default of a parameter typed `executor` or `steps`, and a job that uses anything from an orb
  (a command such as `node/install`, even passed to another command as a step parameter, or an executor such as
  `node/default`), whose own steps aren't in the config, so whether they read a pipeline value can't be seen. If you
  know an orb's commands read none, list it, pinned to an exact version, and its jobs skip again; moving the pin reruns
  them:

  ```yaml
  # cigen.yml
  provider: circleci
  circleci:
    orbs:
      node: circleci/node@5.2.0
    orbs_without_pipeline_values: [node]
  workflows:
    ci:
      jobs:
        test:
          image: cimg/node:current
          inputs: ['src/**']
          steps:
            - node/install-packages
            - run: npm test
  ```

- **A pipeline value that only labels output** can leave the job's hash: see [below](#pipeline-values-that-only-label-output).
- **Each instance of a cigen `matrix:` job** skips on its own, as on GitHub Actions: its hash step and the setup job
  both hash it with its entry (`cigen hash --matrix`), so changing one entry's value or inputs reruns only that
  instance. A job that needs the matrix job reruns when any instance does, and keeps every instance it needs.
- **A scheduled pipeline** runs every job, as on GitHub Actions (see [scheduled runs](#scheduled-runs)).
- **Markers expire** 15 days after they're saved, like every CircleCI cache.
- **If planning goes wrong** (a config that doesn't load, a job it can't hash), every job runs. Installing cigen is
  different: if the setup job can't download the release or its checksum doesn't match, the setup job fails, nothing
  continues, and the gate never reports, so the required check waits until you rerun the pipeline. Every job installs
  the same release to hash itself, so continuing without it would only fail later.
- **A job can't halt itself**. `circleci step halt` and `circleci-agent step halt` end a job as a
  success and skip every step after it. cigen ends every CircleCI job with the step that marks it passed for
  `cigen_gate` (and a job that can skip with `Record pass`), so after a halt in any job the gate fails, even when every
  job passed. Those steps can't be moved past a halt: a `when: always` step doesn't run after one either, so don't try
  that fix. To end a job early, write a file (`touch /tmp/done`) and have your later steps exit when it's there
  (`[ -e /tmp/done ] && exit 0`). `cigen validate` warns about a `run` step whose own command calls either form
  (`circleci_step_halt` in `--format json`). It can't see a halt inside a script the step runs.

### Pipeline values that only label output

Some jobs pass a pipeline value only as a label for where their results go. A visual test job might send its
screenshots to a review service under `<< pipeline.id >>`, so that a rerun of the failed jobs adds to the first run's
build. The tests never read it, but the value differs in every pipeline, so the job would never skip. List such a
variable under the job's `label_env`, with the reason:

```yaml
# cigen.yml
provider: circleci
workflows:
  ci:
    jobs:
      visual_tests:
        image: cimg/node:current
        inputs: ['src/**']
        env:
          RESULTS_NONCE: << pipeline.id >>
        label_env:
          RESULTS_NONCE: the review service's build nonce; the tests never read it
        steps:
          - run: npm run test:visual
```

The variable's value leaves the job's hash, and the job skips on its pass again. You vouch for the reason, as with
`trust_inputs`: if a step's result does depend on the value, a pass with one value skips a run with another. Only the
listed variables change. A pipeline value anywhere else in the job counts as before, the same value in a step or
another variable included. An entry with no reason, or one naming a variable the job's `env` doesn't set, is an error.
So is `label_env` in a config that generates for GitHub Actions, which doesn't read it yet.
The variable's name stays in the hash, so adding or renaming it reruns the job once.

A job that skips sends nothing to the service. To report the skip, give the job a
[`when_skipped`](/docs/jobs/#when_skipped) stand-in.

### An HTTP pass store on CircleCI

> Checked in cigen's CircleCI simulator against CircleCI's documentation, not yet against CircleCI itself.

An [HTTP pass store](#an-http-pass-store) works on CircleCI too, in place of the cache, and only a pipeline of `main`
can write the passes every branch reads:

```yaml
# cigen.yml
provider: circleci
pass_store:
  url: https://store.example.com/cigen
workflows:
  ci:
    jobs:
      test:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: make test
```

- The setup job hashes the jobs as before, then `cigen plan --circleci-continue --store-url` looks them all up in one
  request, signed in with the pipeline's OpenID Connect token (`circleci run oidc get --v3`, audience `cigen`). The
  `restore_cache` lookups go away.
- A job that passed hands its hash to `cigen_gate` through the workspace (every container of a job with `parallelism`,
  so it needs no recorder job), and the gate installs cigen and records each job whose containers all passed with the
  same hash in this workflow (`cigen record`), before it checks them. A rerun from failed is a new workflow, so the
  passes of the run it reruns never add up with its own. A file in the workspace that isn't one hash records nothing.
- The store decides each pass's scope from the token, never from what the job sends. CircleCI's token says where the
  checkout and the config came from, so a pipeline is trusted only when both are the default branch of the project's
  own repository: a branch that edits its config to write `main`'s passes still gets its own branch in both, and a
  fork build is refused. Every pipeline of `main` is trusted, whatever started it (a push, a schedule, the API): it runs
  `main`'s code under `main`'s config, and every pipeline value a job uses is in its hash. A job rerun with SSH hands
  on no pass: each job leaves its hash for the gate only when its own token says `ssh-rerun: false`, and the store
  refuses a record from a token that doesn't. That stops an accidental record, not a deliberate one: someone working
  in an SSH rerun on `main` can write the file the gate reads before the job persists it, and the gate records it with
  its own token, as they could save a pass to the cache without a store.
- Every job can get the same kind of token the gate records with (`circleci run oidc get`), so a job's own commands
  could record a pass, as they could save one to the cache without a store. The store still scopes it by the token, so
  only code that runs on `main` under `main`'s config can write a pass `main` trusts.
- Every way the store can fail runs the job, as on GitHub Actions: no token (a fork build gets none unless the project
  passes secrets to forks, and the store refuses its token then), a refusal, the store down or slow, any answer but the
  protocol's. A record that fails is a warning in the gate's log; the gate still judges the jobs alone.
- Only the HTTP store: an S3 bucket's write key would be readable by every branch on CircleCI, so `cigen validate`
  refuses `pass_store: { s3 }` there for now.

## Where it's going

Pass records already live in the GitHub Actions cache, an HTTP store (VisualCI's free one or your own) or an
S3-compatible bucket. Next: self-hosted stores such as Redis. If a store can't be reached, every job runs: skipping
must never fail or block a build. See the [roadmap](/docs/roadmap/).
