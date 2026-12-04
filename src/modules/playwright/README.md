# `playwright` module

Installs Playwright's browsers and, on Linux, the system packages they need. The browsers are cached by Playwright's
version. The packages' `.deb` files are cached too, so a job whose packages are cached doesn't wait on a slow apt
mirror, and only one branch writes that cache.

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

| Parameter     | Default      | Meaning                                                                                                   |
| ------------- | ------------ | --------------------------------------------------------------------------------------------------------- |
| `browsers`    | `[chromium]` | the browsers to install: `chromium`, `chromium-headless-shell`, `firefox`, `webkit`, `chrome` or `msedge` |
| `system_deps` | `true`       | install the system packages the browsers need (`--with-deps`)                                             |
| `deb_cache`   | `true`       | keep those packages' `.deb` files in the cache (with `system_deps`)                                       |
| `save_branch` | `main`       | the only branch that saves the `.deb` cache; other branches read it                                       |
| `path`        | `.`          | the directory whose `package.json` depends on Playwright                                                  |

- `path`'s `package.json` must depend on `@playwright/test` or `playwright`, and the package manager comes from it the
  way the `node` module finds it: `packageManager`, else the one lockfile. Playwright runs with `npx`, `pnpm exec` or
  `yarn`.
- `deb_cache: true` with `system_deps: false` is an error; `system_deps: false` alone turns the `.deb` cache off.
- GitHub Actions only, so far. The caches work on Linux runners: the `.deb` steps run only on Linux, and the browser
  cache holds `~/.cache/ms-playwright`, Playwright's directory on Linux.

## What it adds to a job

**GitHub Actions**, after the `node` module's steps:

1. A step that reads the installed Playwright's version (`playwright --version`) and a checksum of
   `/etc/os-release`. It fails if Playwright isn't installed, rather than letting `npx` download the latest.
2. `actions/cache` of `~/.cache/ms-playwright`, keyed by the runner's OS and architecture, Playwright's version and
   the browsers.
3. With `deb_cache` (on Linux):
   1. `actions/cache/restore` of `~/.cache/playwright-debs`, keyed by the architecture, the OS release, Playwright's
      version and the browsers, falling back to the newest cache for the same OS release.
   2. A step that points apt's download directory at `~/.cache/playwright-debs` and tells it to keep what it
      downloads (in `/etc/apt/apt.conf.d/90cigen-playwright-debs`), then runs `playwright install-deps <browsers>`.
   3. A step that always runs: it removes that apt configuration, gives the directory back to the runner's user, and
      deletes every `.deb` that isn't an installed package at its installed version, so the cache holds only what
      this job used.
   4. `actions/cache/save` of the directory, only on `save_branch`, only when the restore wasn't an exact hit, and
      only when there's a `.deb` left to save. Pull requests and other branches read `save_branch`'s cache and never
      write one of their own.
4. `playwright install <browsers>`, with `--with-deps` when `system_deps` is on and `deb_cache` is off.

Commands run after `cd <path> &&` when `path` isn't `.`.

## Inputs

The module adds these files, inside `path`, to the hash of every job that uses it: `package.json`, the package
manager's lockfile (which pins Playwright, and so the browsers and packages it installs) and `playwright.config.*`.
Its parameters and the steps it adds go into the hash too, so a job reruns when either changes.

## Pinned actions

| Action                                                         | Release | Commit                                     |
| -------------------------------------------------------------- | ------- | ------------------------------------------ |
| `actions/cache`, `actions/cache/restore`, `actions/cache/save` | v6.1.0  | `55cc8345863c7cc4c66a329aec7e433d2d1c52a9` |
