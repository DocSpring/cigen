# `node` module

Installs Node, and pnpm or Yarn at the version your project pins (npm is the one that comes with Node), runs a frozen
install, and caches the package manager's downloads.

```yaml
jobs:
  lint:
    modules: [node]
    inputs: ['src/**']
    steps:
      - run: pnpm lint
```

## Parameters

| Parameter         | Default                                                                                                          | Meaning                                                                                       |
| ----------------- | ---------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| `version`         | what `.nvmrc` or `.node-version` in `path` or the root says, else `package.json`'s `engines.node`, else an error | a Node version, or `preinstalled` for the Node the image or runner already has                |
| `package_manager` | `package.json`'s `packageManager`, else the one lockfile present, else an error                                  | `npm`, `pnpm` or `yarn`                                                                       |
| `install`         | `true`                                                                                                           | run a frozen install (`npm ci`, `pnpm install --frozen-lockfile`, `yarn install --immutable`) |
| `cache`           | `true`                                                                                                           | cache the package manager's downloads                                                         |
| `path`            | `.`                                                                                                              | the directory holding `package.json` and the lockfile                                         |

- The version file is `.nvmrc` or `.node-version` in `path`, else at the root. Two in one directory, or a file and
  `version:`, are an error. `version: preinstalled` ignores them.
- Without a version file, `engines.node` in `path`'s `package.json` pins Node: GitHub's `setup-node` takes the range
  (`>=20 <23`) and installs the newest Node in it. On CircleCI the image must match: its tag must be an exact version
  in the range. A version file wins over `engines`: it's the exact version, and `engines` the range
  the package accepts.
- pnpm and Yarn need a version in `packageManager` (Corepack's convention, such as `"packageManager": "pnpm@9.15.0"`).
  Without `packageManager`, the module uses npm, pnpm or Yarn by the one lockfile in `path`; two lockfiles are an
  error that names both. Bun isn't supported yet.
- npm is the one bundled with the Node installed: a version in `"packageManager": "npm@<version>"` picks npm but isn't
  installed.
- On GitHub, a loose version (`22`, `22.11`, `lts/*`, `lts/jod`, `node`, an `engines.node` range) is hashed as the
  newest release in `https://nodejs.org/dist/index.json` it takes in (`CIGEN_NODE_DIST_URL` for a mirror), so a new Node
  release that the version allows reruns the job. If the index can't be fetched, or no release satisfies the version,
  the job runs with a warning. Prereleases are left out. The job's hash step writes the release it resolved as an output
  (an exact version as itself), and `setup-node` installs exactly that release, from nodejs.org if its own manifest
  doesn't list it yet. The output is named by the module's `path` (`node_release_<digest of the path>`), not its
  version, so a version changed in `.nvmrc` or `engines.node` without regenerating still reaches `setup-node`. A planned
  job (`skip: planner`) gets the planner's release through `cigen hash --node-releases`, so it installs the release its
  plan hashed. When the version couldn't be resolved, or the job has no hash step, `setup-node` gets the version as
  written (or the version file) with `check-latest: true`, so it doesn't take an older Node from the runner's tool
  cache. A version cigen can't resolve (`lts/-1`, `stable`) is an error. `preinstalled` is the runner's Node, outside
  the hash.
- On CircleCI, Node comes from the job's image: a `node` or `cimg/node` image tagged with an exact version the pin
  takes in (`cimg/node:22.12.0` for `22`), never a tag that moves (`cimg/node:22`, `node:lts`). A digest pins the
  image, so its tag only has to match. The image is in the hash, so a new tag reruns the job.
- A frozen install and the cache need the lockfile; without one, set `install: false` and `cache: false`.

## What it adds to a job

The install is `npm ci`, `pnpm install --frozen-lockfile`, `yarn install --immutable` (Yarn 2 and later) or
`yarn install --frozen-lockfile` (Yarn 1), after `cd <path> &&` when `path` isn't `.`.

**GitHub Actions**:

1. pnpm: `pnpm/action-setup`, which installs the version `packageManager` names (with `package_json_file` when `path`
   isn't `.`). Yarn: a step that installs the pinned Corepack (below) and enables it.
2. `actions/setup-node`, with `node-version-file` or `node-version` (neither for `preinstalled`), and with `cache` set
   to the package manager and `cache-dependency-path` to the lockfile, or `package-manager-cache: false` without the
   cache.
3. The install.

**CircleCI**: Node comes from the job's image. With a pinned version, the image must be `node` or `cimg/node` with a
tag that starts with that version (`cimg/node:22.11.0` for `22`), or generation fails and says what to change; any
other image needs `version: preinstalled`. Then:

1. pnpm and Yarn: a step that installs the pinned Corepack in `~/.corepack`, enables it in `~/.corepack/bin` and puts
   that on `PATH`. For pnpm it also sets the store to `~/.pnpm-store` (`npm_config_store_dir`, and
   `pnpm_config_store_dir` for pnpm 11).
2. With `install` and `cache`, `restore_cache` keyed by the architecture, the package manager and the lockfile, with a
   fallback to the newest cache for the same package manager.
3. The install.
4. After the job's steps, `save_cache` of `~/.npm`, `~/.pnpm-store`, `~/.cache/yarn` (Yarn 1), or for Yarn 2 and
   later both `~/.yarn/berry/cache` and `<path>/.yarn/cache` (Yarn 2 and 3 keep the cache in the project unless
   `enableGlobalCache` is on).

The module always installs Corepack 0.36.0 with npm rather than using the one bundled with Node: older bundled
releases (such as Node 22.11's) can't verify the signatures of current pnpm and Yarn releases.

## Inputs

npm, pnpm and Yarn walk up from the package for their config and workspace files, so the module adds these files in
`path` and in every folder above it, up to the project root, to the hash of every job that uses it: `package.json`,
the lockfiles (`package-lock.json`, `npm-shrinkwrap.json`, `pnpm-lock.yaml`, `yarn.lock`), `pnpm-workspace.yaml`,
`.npmrc`, `.yarnrc`, `.yarnrc.yml`, the pnpmfile (`.pnpmfile.cjs`, `.pnpmfile.mjs`), `.yarn/cache/**`,
`.yarn/patches/**`, `.yarn/plugins/**`, `.yarn/releases/**`, `patches/**`, `.nvmrc` and `.node-version`. It also adds
every tracked `package.json`, `.npmrc`, `.yarnrc`, `.yarnrc.yml` and `patches/**` under `path` (a step can run the
package manager inside a nested package), the version file it found (`engines.node` lives in `package.json`, already
among them), and the files the config names at paths of its own: a pnpmfile that `pnpmfile` names in
`pnpm-workspace.yaml` or `.npmrc`, and Yarn's `yarnPath`, `plugins` paths, `cacheFolder` and `patchFolder` in
`.yarnrc.yml` (in those folders and in every tracked `.yarnrc.yml` under `path`), each relative to the config's
folder. One of those outside the project is an error. Its parameters and the steps it adds go into the hash too, so a job reruns when either changes.

Patches in a folder of your own (pnpm's `patchedDependencies` or Yarn's `patch:` protocol pointing outside `patches/`
and `.yarn/patches/`) aren't added: add that folder to the job's `inputs`.

## Pinned actions

| Action               | Release | Commit                                     |
| -------------------- | ------- | ------------------------------------------ |
| `actions/setup-node` | v7.2.0  | `8fccf151e3ba8038c300f83b40c8fd1e94f9c5ce` |
| `pnpm/action-setup`  | v6.1.1  | `73e46992e05b19abd31f2f3c20e0e7370d762115` |
