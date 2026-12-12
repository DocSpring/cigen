# `playwright` module

Installs Playwright's browsers and, on Linux, the system packages they need. The browsers are cached by Playwright's
version. The packages' `.deb` files are cached too, so a job whose packages are cached doesn't wait on a slow apt
mirror. Both caches work on GitHub Actions and CircleCI.

Playwright's [CI docs](https://playwright.dev/docs/ci) advise against caching browsers, since a restore can take as
long as the download. Measured on GitHub's Linux runners with Playwright 1.66.0, the restore was faster in 29 of 32
jobs, two to five times on Azure machines. It lost by 2–3 s only for chromium alone on x64 machines outside Azure
([measurements](https://github.com/DocSpring/cigen/blob/main/internal_docs/MODULE_CACHES.md)).

```yaml
jobs:
  e2e:
    image: ubuntu-24.04
    modules: [node, playwright]
    inputs: ['src/**', 'e2e/**']
    steps:
      - run: pnpm exec playwright test
```

List `node` before `playwright`: Playwright runs from the project's `node_modules`, which the `node` module installs.
Without it, generation fails and says so.

## Parameters

| Parameter     | Default                                                       | Meaning                                                                                                                                                                                                      |
| ------------- | ------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `browsers`    | `[chromium]`                                                  | the browsers to install: `chromium`, `chromium-headless-shell`, `firefox`, `webkit`, `chrome` or `msedge`                                                                                                    |
| `system_deps` | `true`                                                        | install the system packages the browsers need (`--with-deps`)                                                                                                                                                |
| `deb_cache`   | `true`                                                        | keep those packages' `.deb` files in the cache (with `system_deps`)                                                                                                                                          |
| `save_branch` | the repository's default branch on GitHub, `main` on CircleCI | on GitHub, the only branch that saves the browser and `.deb` caches, which other branches restore; on CircleCI, the branch whose caches other branches fall back to. `"*"`: every branch saves (GitHub only) |
| `path`        | `.`                                                           | the directory whose `package.json` depends on Playwright                                                                                                                                                     |

- `path`'s `package.json` must depend on `@playwright/test` or `playwright`. The package manager comes from the nearest
  folder, from `path` up, whose `package.json` has `packageManager` or that has a lockfile, so a workspace member uses
  its workspace root's. Playwright runs with `npx --no --`, `pnpm exec` or `yarn`, none of which downloads it.
- A job can list `playwright` twice with different `path`s; the step ids carry the path.
- `deb_cache: true` with `system_deps: false` is an error; `system_deps: false` alone turns the `.deb` cache off.
- The browser cache holds `~/.cache/ms-playwright`, Playwright's directory on Linux. On macOS, where Playwright uses
  `~/Library/Caches/ms-playwright`, the first step links that to `~/.cache/ms-playwright`, so the browsers are cached
  there too and the tests find them through the link. A macOS runner that already has `~/Library/Caches/ms-playwright`
  keeps it, and its browsers aren't cached. The OS part of the key is a checksum of `/etc/os-release` on Linux and of
  macOS's major and minor version (`sw_vers -productVersion`) on macOS, as Playwright downloads a build for each.
- The `.deb` cache works on Linux: its steps run only on Linux runners on GitHub (a CircleCI docker job is Linux).
  Root (a container job) runs apt without `sudo`.
- The job's hash is the same on both providers: the module adds the same inputs and parameters to it on each.
- Not in the hash: `chrome` and `msedge` install globally at the vendor's current stable release, outside
  `~/.cache/ms-playwright` and outside the cache, and the system packages come from the apt mirror at whatever versions
  it has. Neither change reruns a job that passed.

## What it adds to a job

**GitHub Actions**, after the `node` module's steps:

1. A step that reads the installed Playwright's version (`playwright --version`) and a checksum of the OS release
   (`/etc/os-release`, or macOS's version), and on macOS links the browser directory to `~/.cache/ms-playwright`. It
   fails if Playwright isn't installed, rather than letting `npx` download the latest.
2. `actions/cache/restore` of `~/.cache/ms-playwright`, keyed by the runner's OS and architecture, the OS release
   (Playwright downloads a build per distribution into the same directory), Playwright's version and the browsers.
3. With `deb_cache` (on Linux):
   1. `actions/cache/restore` of `~/.cache/playwright-debs`: the newest cache for the architecture, OS release and set of
      browsers (jobs with other browsers need other packages, so they keep their own caches).
   2. A step that points apt's download directory at `~/.cache/playwright-debs` and tells it to keep what it
      downloads (in `/etc/apt/apt.conf.d/90cigen-playwright-debs`), then runs `playwright install-deps <browsers>`.
   3. A step that always runs: it removes that apt configuration, gives the directory back to the runner's user, and
      deletes every `.deb` that isn't an installed package at its installed version, so the cache holds only what
      this job used. It names the cache key for the `.deb` files left.
   4. `actions/cache/save` of the directory under that key, only on a `push`, `workflow_dispatch` or `schedule` run of
      `save_branch`, or the `closed` run of a pull request merged into it, only when it differs from the key restored,
      and only when there's a `.deb` left to save. When the mirror moves on, the next run on `save_branch` saves the new
      set, so the cache follows it. Pull requests and other branches read `save_branch`'s cache and never write one of
      their own.
4. `playwright install <browsers>`, with `--with-deps` when `system_deps` is on and `deb_cache` is off.
5. `actions/cache/save` of `~/.cache/ms-playwright` under the key of step 2, when the restore missed, only on a `push`,
   `workflow_dispatch` or `schedule` run of `save_branch`, or the `closed` run of a pull request merged into it. Open
   pull requests, merge groups and other branches restore `save_branch`'s browsers and save none, so a pull request that
   bumps Playwright doesn't evict them from the repository's 10 GB cache.

Unset, `save_branch` is the repository's default branch on GitHub and `main` on CircleCI, which has no value for the
default branch: where it's another, set `save_branch`, or no branch restores another's caches there.
`save_branch: "*"` (quoted) lets every branch save both caches on GitHub, pull requests and merge groups included,
still never under `pull_request_target`, `issue_comment` or `workflow_run`; CircleCI refuses it, since its keys name
the branch the others fall back to.

**CircleCI**, after the `node` module's steps, the same steps with CircleCI's cache. CircleCI has no step outputs, so
the first step writes what the keys need to files in the job's checkout, under `path`'s `node_modules/.cache`, which
the keys read with `checksum`. Its cache is one
scope for every branch, so each branch saves under a key that names it, and restores its own newest cache first, then
`save_branch`'s; a branch never restores another feature branch's browsers or packages.

1. A step that reads the installed Playwright's version and a checksum of the OS release (linking the browser directory
   on macOS, as on GitHub), and writes them, with the
   browsers, to `node_modules/.cache/cigen-playwright/playwright_version-browsers` and `…-os` in `path` (the step id's
   suffix for `path` goes into the names, as on GitHub).
2. `restore_cache` of `~/.cache/ms-playwright`, keyed by the architecture, Playwright's version, the OS release and the
   browsers, then the branch.
3. With `deb_cache`, the same install and prune steps as on GitHub (the prune step has `when: always`), between a
   `restore_cache` of `~/.cache/playwright-debs` keyed by the architecture, the OS release and the set of browsers,
   then the branch, and a `save_cache` under a key that also names the `.deb` files left. Every branch saves its own,
   and CircleCI skips a save whose key exists already, so a new key is saved only when the packages change. When no
   `.deb` is left (an image that has the packages already), the prune step removes the directory and the save stores
   nothing. Off Linux (a `macos:` job) both apt steps stop at once.
4. `playwright install <browsers>`, with `--with-deps` when `system_deps` is on and `deb_cache` is off.
5. `save_cache` of `~/.cache/ms-playwright` under its key.

CircleCI can't skip a `save_cache` on a condition, so the first run on each new branch saves its own copy of the
browsers (hundreds of MB) and of the `.deb` files, even when it restored `save_branch`'s. They expire with CircleCI's
cache retention.

Commands run after `cd <path> &&` when `path` isn't `.`.

## Inputs

The module adds `package.json` and `playwright.config.*` in `path`, and the package manager's lockfile (which pins
Playwright, and so the browsers and packages it installs; at the workspace root for a workspace member) to the hash of
every job that uses it.
Its parameters and the steps it adds go into the hash too, so a job reruns when either changes.

## Under a merge queue

(unreleased, on main) `playwright` tests the branch and the event only to decide whether to save its cache, so with
`skip: planner` under a merge queue a job that uses it still skips on `main` after its merge group passed
([`main` after the queue](https://cigen.dev/docs/skipping/#main-after-the-queue)). Its cache isn't refreshed on that
run; the next run of the job on `main` refreshes it.

## Pinned actions

The module writes `actions/cache/restore` and `actions/cache/save`, each pinned to a full commit SHA with its release in
a comment. The pins come from cigen's one table, `src/actions/action.yml`, which Dependabot keeps current.
