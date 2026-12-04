# `kache` module

Caches the job's Rust compiles with [kache](https://github.com/kunobi-ninja/kache), a content-addressed build cache
that wraps `rustc`. List it after the `rust` module, whose toolchain it wraps.

```yaml
jobs:
  test:
    modules:
      - rust
      - kache
    inputs: ['src/**']
    steps:
      - run: cargo test
```

## Parameters

| Parameter     | Default                               | Meaning                                                            |
| ------------- | ------------------------------------- | ------------------------------------------------------------------ |
| `version`     | the release the module pins (`2.5.0`) | a kache release, such as `2.5.0`                                   |
| `save_branch` | `main`                                | the only branch that saves the kache store; other branches read it |

The module installs the release it pins, never "latest", so a job runs the same kache on every commit. A new cigen
version may pin a newer release, and `version:` picks another one.

## What it adds to a job

Both providers set `KACHE_ADAPTIVE_INCREMENTAL=0` for the job's steps: the rust module caches `target/`, and kache
neither stores nor uploads crates it compiles incrementally.

- **GitHub Actions**: `kunobi-ninja/kache-action` with `version` set, the store in the Actions cache (`github-cache`)
  under the job's own key prefix (`cache-key-prefix: kache-<job>`), and `pr-comment: false` (so the job needs no
  `pull-requests: write`). `save-cache` is true only on `save_branch` and under a trigger that runs its own ref's code
  (`push`, `pull_request`, `merge_group`, `workflow_dispatch`, `schedule`): `pull_request_target`, `issue_comment` and
  `workflow_run` run on the default branch's ref but can build a pull request's code, so they never save. The step has
  `continue-on-error: true`. When it fails, the next step clears `RUSTC_WRAPPER`, which the action exports as soon as
  kache is unpacked, so the job compiles without kache instead of failing to find it.
- **CircleCI**: `restore_cache` of `~/.cache/kache` from `save_branch`'s newest save, then a run step that downloads the
  release archive for the runner (Linux or macOS, x86_64 or arm64), checks it, puts `kache` and
  `kache-engine` in `~/.local/bin` and only then sets `RUSTC_WRAPPER`. If any of that fails, the step warns and Cargo
  compiles without kache. After the job's steps, `kache daemon stop`, then `save_cache` under a key with the job, the
  branch and the revision. On every branch but `save_branch` the store is emptied before the save, and only
  `save_branch`'s keys are restored, so nothing another branch's generated config compiled reaches its builds. That holds
  only for configs cigen generated: CircleCI's cache is shared by every branch, and a branch whose config saves under
  `save_branch`'s key isn't stopped (STATUS known problem 28). The branch comes from `$CIRCLE_BRANCH` in the shell, not a
  pipeline value.

Each job keeps its own store (its name is in the key), because a cache key is written once: jobs sharing one would keep
only the first job's store.

The CircleCI download is checked against SHA-256 checksums the module pins for its default version, so it proves the
archive is the one the module was written against. With another `version:`, the module can only check the `.sha256`
from the same release, which proves the download is complete but not where it came from.

## A cache never decides a skip

`cigen hash` decides whether the job runs before kache is installed, and the store is never an input, so nothing in it
can make a job skip. A miss, an empty store or a failed setup only costs compile time. A kache that installed but then
fails a compile fails the job.

## Inputs

kache reads the nearest `.kache.toml`, so every tracked `.kache.toml` is an input. The pinned version and action commit
are in the steps the module adds, which are in the hash too, so a new version reruns every job that uses the module.

## Not yet

- On GitHub Actions, kache-action keys the store by its prefix, kache's version, the platform and a hash of
  `Cargo.lock`, and a cache key is written once. So `save_branch` saves a job's store once per `Cargo.lock`: later runs
  restore that store, and what they compile isn't saved until `Cargo.lock` changes. The store gets staler, which costs
  compile time, never a wrong result. CircleCI saves under the revision, so it refreshes on every `save_branch` build.
- Remote stores (S3-compatible, GCS, OCI), C and C++ compiles, and Windows runners.

## Pinned actions

| Action                      | Release | Commit                                     |
| --------------------------- | ------- | ------------------------------------------ |
| `kunobi-ninja/kache-action` | v1      | `061011817fd04b0e460f79d6bb3c115b1fc8f029` |
