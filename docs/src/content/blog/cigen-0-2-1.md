---
title: cigen 0.2.1
description:
  A skipped GitHub job no longer needs a runner, CircleCI jobs skip, and a new Rust or Node release reruns the jobs that
  use it. What's in cigen 0.2.1, and what still doesn't work.
published: 2026-12-05
draft: true
---

<!--
Draft until 0.2.1 is tagged. Before publishing:
- mockci changes (#101, #112) are test-harness only and stay out of the post.
- Check every link and the install line against the released docs, and set `published` to the release date.
-->

cigen 0.2.1 is out. In the [0.2.0 release](/blog/cigen-0-2-0/), a skipped job still started a GitHub runner, and
CircleCI jobs didn't skip at all. This one adds a planner that decides before any GitHub job starts, adds skipping on
CircleCI, fixes the false skip we warned about in 0.2.0's limits (a new Rust or Node release didn't rerun anything), and
makes matrix entries skip one by one.

```sh
curl -fsSL https://cigen.dev/install.sh | sh
```

Releases now include Windows builds (x86_64 and arm64), and the same script installs them under Git Bash, MSYS2 or
Cygwin.

## Skipped GitHub jobs never start

In 0.2.0, a GitHub job skipped from inside itself: it got a runner, checked out, installed cigen and hashed, then
stopped. In cigen's own CI that took a median of 28 seconds, which GitHub bills as a minute. Now a workflow with
`skip: planner` decides first. A `cigen_plan` job hashes every planned job and looks up its pass, and a job whose pass
exists gets no runner at all. A `cigen_gate` job, the one check to require, fails when any job failed or was cancelled,
and records the passes of the jobs that ran. If the planner itself fails, every job runs.

The cost is one small job (checkout, install and hashing) before any other job starts. Some jobs aren't planned and run
as they would without it: jobs with no inputs, jobs that run GitHub's own matrix, jobs with `checkout` options, and jobs
whose `if:` calls `failure()`, `always()` or `cancelled()`. Every job the first three need runs too, on every commit, so
a `test` job without inputs or with a GitHub matrix keeps the `build` job it needs from ever skipping. Give it inputs,
or use a cigen `matrix:` instead of GitHub's: each instance is planned on its own.
[The planner](/docs/skipping/#the-planner) has the details.

## CircleCI jobs skip

CircleCI can't skip a job from inside it, so cigen decides before the jobs exist. The generated setup workflow installs
cigen, hashes every job, looks up each hash in the CircleCI cache (on the pipeline's branch, then `main`), and continues
the pipeline without the jobs that already passed. A skipped job never starts, so it costs nothing. `cigen_gate` stands
for the skipped jobs as the one required check, since a job that's left out doesn't appear in CircleCI at all.
[Skipping on CircleCI](/docs/skipping/#on-circleci) has the details.

A job with `parallelism` skips too. Its recorder job, `cigen_record_<job>`, runs once every container has passed and
saves the job's pass, so a job whose containers didn't all pass records nothing.

A job's `circleci:` block now reaches the generated job (`working_directory`, `shell`, `machine` and the rest), and a
job with no `image` runs in `cimg/base`, where 0.2.0 wrote a GitHub runner label as its image. The shallow checkout
(`checkout: { shallow: true }`) fails when it can't check out the pipeline's commit, where it used to check out the
branch's tip, which can be a newer commit. Pipeline parameters reach the continued pipeline unchanged: a string with a
`"` or a newline used to stop the pipeline from continuing, and a backslash could arrive changed.

## A new Rust or Node release reruns the jobs that use it

In 0.2.0, a floating toolchain such as `stable` was hashed as the word `stable`, so a job kept skipping after a new Rust
release (#46). Now the `rust` module resolves the channel when it hashes a job: `cigen hash` fetches the channel's
current manifest checksum from `static.rust-lang.org`. If the fetch fails, the job runs. `cigen explain` shows what each
channel resolved to, and `cigen replay` resolves channels as of each commit's date.

On GitHub, the `node` module does the same for a loose Node version (`22`, `lts/*`, an `engines.node` range): it hashes
the newest release the version takes in, read from `nodejs.org/dist/index.json`, so a new matching Node release reruns
the job. If the index can't be fetched, or no release satisfies the version, the job runs with a warning. Replay
resolves it as of each commit's date, and the module sets `check-latest: true` on `actions/setup-node` for a loose
version, so the job installs the newest release rather than an older one in the runner's tool cache.

This covers the `rust` module's toolchain and the `node` module's version. A toolchain or Node version a step installs
itself and a moving image tag (`rust:latest`) are still hashed as written, so pin those
([known gaps](/docs/inputs/#known-gaps)).

## Matrix entries skip one by one

On GitHub Actions and CircleCI, each instance of a cigen `matrix:` job now has its own hash and skips on its own, so
changing one entry reruns only that entry. In 0.2.0 every instance ran on every commit. Instances also get their entry's
values anywhere the job says `${{ matrix.<key> }}`, including module parameters, so
`rust: { toolchain: '${{ matrix.rust }}' }` installs each entry's toolchain.

An `if:` that reads the matrix (`if: matrix.target != ''`) gets each instance's value too, and so does a command whose
steps read the matrix. Values may be strings, booleans or integers. A read cigen can't fill in, such as
`toJSON(matrix)`, is an error, so no `matrix.` reference reaches a generated job.

## Which runs record a pass

On GitHub Actions, a job records its pass only under `push`, `pull_request`, `merge_group`, `workflow_dispatch` and
`schedule`. Under `issue_comment`, `pull_request_target`, `workflow_run` and the rest, a job runs on input it doesn't
control, usually with `main`'s cache, so it may skip on a pass but never saves one. A scheduled run never skips: a
nightly build exists to catch what changed outside the repository.

## Symlinks hash by what they point at

A tracked symlink now hashes by where it points and what it points at: a file's content, or the files under a directory.
Changing a link's target reruns the job, even when the target is outside the job's inputs. In 0.2.0 a link to a
directory stopped `cigen hash` ("Is a directory"), so every job whose inputs included one failed (#97). A link that
leaves the project or dangles now hashes instead of failing.

## The node module follows patches and local packages

The `node` module now hashes the files that `package.json` and `pnpm-workspace.yaml` point the install at, wherever they
are in the project: pnpm's `patchedDependencies`, Yarn's `patch:` paths, `file:` tarballs and directories, a `link:` or
`portal:` package's `package.json`, and Yarn's `exec:` scripts, followed into each local package's own manifest. In
0.2.0, a patch outside `patches/` or a vendored tarball could change without rerunning the job. A referenced file git
doesn't track, or a reference cigen can't read, makes the job run every time, with a warning.

## New modules

- **`services`** runs Postgres, Redis or MySQL beside the job, waits until each accepts connections, and sets the
  variables a job connects with ([services](/docs/modules/#the-services-module)).
- **`kache`** caches Rust compiles with [kache](https://github.com/kunobi-ninja/kache), at a pinned release
  ([kache](/docs/modules/#the-kache-module)).
- **`ruby`** installs Ruby (`ruby/setup-ruby` on GitHub, the job's `cimg/ruby` image on CircleCI), runs a frozen
  `bundle install` and caches the gems. `.ruby-version`, `Gemfile`, the lockfile and the gemspecs are inputs, and a
  nightly Ruby (`head`) is refused, since it changes under one name ([ruby](/docs/modules/#the-ruby-module)).

`cigen validate` now expands modules for every provider, as `generate` does, so a config that validates generates. Job
and step `env` values may be numbers or booleans. The full list is in the
[changelog](https://github.com/DocSpring/cigen/blob/main/CHANGELOG.md).

## Upgrading from 0.2.0

- Every job runs once after upgrading: cigen's version is part of every hash. Jobs that use the `rust` module with a
  floating toolchain will also rerun with each Rust release from now on.
- The `node` module fails generation when a dependency spec, patch or override names a path outside the project
  (`file:/opt/lib`, `link:~/lib`), since cigen can't hash it. Move it into the project.
- Jobs whose `node` module has a loose Node version get a new hash once, and again with each matching Node release.
- On CircleCI, the `node` module needs the job's image tagged with an exact version the pin takes in
  (`cimg/node:22.12.0`): a moving tag (`cimg/node:22`, `node:lts`) fails generation, since the job would keep skipping
  on a Node it never ran on. A digest-pinned image only has to match.
- A `\` in an `inputs` glob or input group is an error, unless it escapes a glob character. `docs\guide` or `src\*.rs`
  silently matched nothing, since `\` escapes the next character, so editing those files never reran the job. Write
  paths with `/`.
- The `rust` module refuses a `rust-toolchain.toml` with no `channel`, because rustup would fall back to whatever the
  runner has. Add `channel = "stable"` (or a version) under `[toolchain]`.
- To use the planner on GitHub, add `skip: planner` to the workflow and make `cigen_gate` the branch's required check
  (`cigen_gate_<workflow>` with several planned workflows).
- On CircleCI, enable dynamic config ("setup workflows") in the project's settings, and make `cigen_gate` the required
  check. `parallelism` must be a whole number: a parameter (`<< parameters.n >>`) or a quoted string is an error, since
  cigen needs the count to check every container.

## What doesn't work yet

- On GitHub Actions, the planner is opt-in. Without `skip: planner`, a skipped job still starts a runner. Under it, the
  jobs it can't plan (no inputs, GitHub's own matrix, `checkout` options, an `if:` with `failure()`, `always()` or
  `cancelled()`) still start one, and every job the first three need runs on every commit. Giving a job inputs, or a
  cigen `matrix:` in place of GitHub's, lets its needs skip.
- On CircleCI, a job that uses pipeline values (`<< pipeline.* >>`) or needs a job that does always runs. CircleCI's
  cache is shared by every branch, so anyone who can push can still write a pass that `main` will trust.
- A CircleCI scheduled pipeline still skips jobs that passed: the never-skip-on-schedule rule is GitHub's only.
- On GitHub, `actions/setup-node` installs the newest release in its own manifest, which can lag nodejs.org by hours. A
  job that runs in that window passes on the older Node, then skips on the newer one. Pin an exact Node version where
  that matters.
- A Windows runner never skips ([#45](https://github.com/DocSpring/cigen/issues/45)). 0.2.1 has the groundwork: Windows
  builds of cigen, run steps that say `shell: bash`, and paths matched and hashed with `/` on Windows, as git writes
  them. The generated install step doesn't fetch the Windows build yet, so skipping there waits for that.
- Passes live in each provider's cache: scoped by branch, evicted after 7 days unused on GitHub and 15 days after saving
  on CircleCI.

If cigen skips a job it shouldn't have, please [open an issue](https://github.com/DocSpring/cigen/issues/new/choose).
That's the bug we most want to hear about.
