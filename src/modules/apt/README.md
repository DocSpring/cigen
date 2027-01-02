# `apt` module

Installs Linux system packages with `apt-get`. The packages' `.deb` files are cached, so a job whose packages are
cached doesn't wait on a slow apt mirror. It works on GitHub Actions and CircleCI, and installs nothing off Linux, so
a matrix that also runs on macOS or Windows needs no `if:`.

```yaml
jobs:
  build:
    image: ubuntu-24.04
    modules:
      - apt:
          packages: [libwebkit2gtk-4.1-dev, librsvg2-dev, xvfb]
    inputs: ['src/**']
    steps:
      - run: cargo build
```

## Parameters

| Parameter     | Default                                                        | Meaning                                                                                                                                                                                        |
| ------------- | -------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `packages`    | required                                                       | the packages to install: Debian package names, each with an optional `=<version>` (`libwebkit2gtk-4.1-dev`, `xvfb=2:21.1.12-1ubuntu1`)                                                         |
| `deb_cache`   | `true`                                                         | keep the packages' `.deb` files in the cache                                                                                                                                                   |
| `save_branch` | the repository's default branch: on CircleCI, `default_branch` | on GitHub, the only branch that saves the `.deb` cache, which other branches restore; on CircleCI, the branch whose cache other branches fall back to. `"*"`: every branch saves (GitHub only) |

- Each package is a Debian package name (lowercase letters, digits, `+`, `-` and `.`), with an optional `=<version>`.
  Anything else is an error, so no shell text in the list reaches the install step.
- The list is sorted. A package listed twice with two versions is an error.
- Don't add your own `apt-get install` step beside it. The module's steps need no `trust_inputs` entry.
- The steps run with `sudo` when the job isn't root, and without it in a root container.

## What goes into the job's hash

The package list, with any pinned versions, goes into the job's hash, with `deb_cache` and `save_branch`. So a changed
list or a changed pin reruns the job. So does a new image or runner label, which the job's hash has already.

## Limits

- **A package the mirror moves to a new version doesn't rerun the job.** cigen can't see the mirror's versions when it
  plans, so a job that passed with one version of an unpinned package skips after the mirror moves to the next. A
  hand-written `apt-get install` step has the same limit, as do the packages the runner image updates. When a job's
  result depends on the exact version, pin it: `libssl-dev=3.0.13-0ubuntu3.5`. Resolving the versions in the planner
  is [#1126](https://github.com/DocSpring/cigen/issues/1126).
- Only apt: no `dnf`, `apk` or Homebrew.

## Steps

**GitHub Actions**, each with `if: runner.os == 'Linux'`:

1. With `deb_cache`:
   1. A step that writes a checksum of `/etc/os-release` to its output.
   2. `actions/cache/restore` of `~/.cache/cigen-apt-debs`: the newest cache for the architecture, the OS release and
      the package list.
   3. A step that points apt's download directory at `~/.cache/cigen-apt-debs` and tells it to keep what it downloads
      (in `/etc/apt/apt.conf.d/90cigen-apt-debs`), then runs `apt-get update` and
      `apt-get install -y <packages>`.
   4. A step that always runs. It removes that apt configuration, gives the directory back to the runner's user, and
      deletes every `.deb` that isn't an installed package at its installed version, so the cache holds only what this
      job used. It names the cache key for the `.deb` files left.
   5. `actions/cache/save` of the directory under that key, only on a `push`, `workflow_dispatch` or `schedule` run of
      `save_branch`, or the `closed` run of a pull request merged into it. It saves only when the key differs from the
      one restored, and only when a `.deb` is left. When the mirror moves on, the next run on `save_branch` saves the
      new set, so the cache follows it.
2. Without `deb_cache`, one step that runs `apt-get update` and `apt-get install -y <packages>`.

**CircleCI**, the same steps with CircleCI's cache. The first step writes the OS release's checksum to
`/tmp/cigen/apt/os`, which the keys read with `checksum`. Its cache is one scope for every branch, so each branch saves
under a key that names it, and restores its own newest cache first, then `save_branch`'s. CircleCI skips a save whose
key exists already, so a new key is saved only when the packages change. Off Linux (a `macos:` job) the install and
prune steps stop at once.

The `playwright` module caches its own packages in `~/.cache/playwright-debs`, under its own keys, so a job can list
both, and neither's prune step deletes the other's files.
