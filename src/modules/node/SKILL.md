---
name: node
description: Set up Node, a package manager (npm, pnpm or Yarn) and a frozen install in a cigen job with `modules: [node]`. Use when a cigen job runs node, npm, pnpm, yarn or npx, instead of writing setup-node, Corepack, install and cache steps by hand.
---

# The `node` module

Add `node` to the job's `modules:` instead of writing setup and install steps:

```yaml
jobs:
  lint:
    modules: [node]
    inputs: ['src/**']
    steps:
      - run: pnpm lint
```

- Pin Node in `.nvmrc`, `.node-version` or a `nodejs` line in `.tool-versions` (or `engines.node` in `package.json`)
  rather than with `version:`. Several version files, and `version:` beside them, are fine when they name the same
  version (a leading `v` aside: `22` doesn't match `22.11.0`); a mismatch is an error naming each. On GitHub a loose
  version (`22`, `lts/*`) follows Node's releases: a new one reruns the job. On CircleCI, Node comes from the job's image:
  use a `cimg/node:<version>` image with an exact version the pin takes in (`cimg/node:22.12.0`, never `cimg/node:22`),
  or `version: preinstalled`.
- Pin pnpm or Yarn with `packageManager` in `package.json` (`"packageManager": "pnpm@9.15.0"`). The module needs it,
  and it reads the package manager from it. A Yarn 1 project (`# yarn lockfile v1` in `yarn.lock`) without
  `packageManager` can pin Yarn with an exact `yarn 1.x.y` line in `.tool-versions` instead; with neither, the module
  refuses.
- The module runs the frozen install (`npm ci`, `pnpm install --frozen-lockfile`, `yarn install --frozen-lockfile` for
  Yarn 1, `yarn install --immutable`). Don't
  add an install step; set `install: false` for a job that doesn't need `node_modules`.
- For a project that isn't at the repository root, set `path:` to the directory with its `package.json`.
- Don't add `package.json`, the lockfile, `.nvmrc` or `.tool-versions` to `inputs`: the module adds them. Declare the
  job's sources.
- Don't write `uses: actions/setup-node`, `pnpm/action-setup` or a cache of the package manager's downloads beside the
  module.
- Leave `save_branch` unset to save from the repository's default branch, or set it to the branch your pushes merge
  into. On GitHub only it saves the cache, so pull requests restore its entries and never evict them from the
  repository's 10 GB cache. `save_branch: "*"` lets every branch save, as before (GitHub only).

Parameters: `version`, `package_manager`, `install`, `cache`, `path`, `save_branch`. An unknown parameter is an error
that names the closest one.
