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

| Parameter         | Default                                                                                                                                                                   | Meaning                                                                                                                                    |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| `version`         | what `.nvmrc`, `.node-version` or a `nodejs` line in `.tool-versions` in `path` or the root says, else `package.json`'s `engines.node`, else an error                     | a Node version, or `preinstalled` for the Node the image or runner already has; version files beside it must name the same version         |
| `package_manager` | `package.json`'s `packageManager`, else the one lockfile present, else an error; Yarn 1 without `packageManager` takes its version from a `yarn` line in `.tool-versions` | `npm`, `pnpm` or `yarn`                                                                                                                    |
| `install`         | `true`                                                                                                                                                                    | run a frozen install (`npm ci`, `pnpm install --frozen-lockfile`, `yarn install --frozen-lockfile` for Yarn 1, `yarn install --immutable`) |
| `cache`           | `true`                                                                                                                                                                    | cache the package manager's downloads                                                                                                      |
| `path`            | `.`                                                                                                                                                                       | the directory holding `package.json` and the lockfile                                                                                      |
| `save_branch`     | the repository's default branch                                                                                                                                           | GitHub: the only branch that saves the download cache; other branches restore it. `"*"`: every branch saves (GitHub only)                  |

- The version file is `.nvmrc`, `.node-version` or a `.tool-versions` with a `nodejs` (or `node`) line, in `path`, else
  at the root. A `.tool-versions` line takes its first version, as asdf and mise do, and text after `#` is a comment; a
  `.tool-versions` without a Node line doesn't pin Node and isn't an input for it. A version that isn't a release
  (`system`, `ref:<git ref>`, `path:<folder>`) is an error naming the file and line. Several version files in one
  directory are fine when they name the same version (a leading `v` aside): setup-node reads the first of `.nvmrc`,
  `.node-version` and `.tool-versions`, and all are hashed. When they disagree, it's an error naming the files and their
  versions. `version:` beside version files is fine when every file names the same version, a leading `v` aside and
  nothing looser (`22` doesn't match `22.11.0`, which `22` would follow past): setup-node gets `version:`, and every
  file is hashed. A mismatch is an error naming `version:` and each file that differs, with its version.
  `version: preinstalled` ignores them. setup-node can't read a `nodejs` line with a comment or a second version after
  it, so for that line it gets the version itself.
- Without a version file, `engines.node` in `path`'s `package.json` pins Node: GitHub's `setup-node` takes the range
  (`>=20 <23`) and installs the newest Node in it. On CircleCI the image must match: its tag must be an exact version in
  the range. A version file wins over `engines`: it's the exact version, and `engines` the range the package accepts.
- pnpm and Yarn need a version in `packageManager` (Corepack's convention, such as `"packageManager": "pnpm@9.15.0"`).
  Without `packageManager`, the module uses npm, pnpm or Yarn by the one lockfile in `path`; two lockfiles are an
  error that names both. Bun isn't supported yet.
- Yarn 1 projects often predate Corepack and pin Yarn in `.tool-versions` instead. Without `packageManager`, a
  `yarn.lock` whose header says `# yarn lockfile v1` and a `yarn` line in `.tool-versions` (in `path`, else at the root)
  with an exact 1.x release (`yarn 1.22.22`) are enough: Corepack installs that release as its default Yarn, the install
  is `yarn install --frozen-lockfile`, and that `.tool-versions` is an input, so a new Yarn reruns the job. Without such
  a line the module refuses, naming both ways to pin Yarn: the runner's own Yarn could change while the hash stays the
  same. A partial version (`yarn 1.22`) is refused too, and so is a leading `v` (`yarn v1.22.22`), which asdf and
  Corepack don't take. A `yarn.lock` from Yarn 2 or later still needs `packageManager`. With `packageManager` set,
  Corepack follows it, and a `yarn` line in `.tool-versions` isn't read.
- Corepack decides the Yarn it runs from more than the pinned default, so for Yarn 1 pinned in `.tool-versions` the
  module reads what Corepack 0.36 reads in `path` and each folder above it, up to the project root. A `packageManager`
  in a `package.json` above `path` is refused, since Corepack would run that release. `devEngines.packageManager` must
  be `{"name": "yarn", "version": "<the pinned release>"}`: another release runs instead of the pinned one, a range
  resolves to the newest matching release, and any other shape (an array, a string, no name, no version) is refused, as
  cigen can't read it exactly. A `.corepack.env` there, or a tracked one under `path`, is refused: it can point Corepack
  at another home folder, without the pinned default. A nested package's `package.json` needs nothing more: Corepack
  reads past it to `path`'s, so its `devEngines` never decides the release, and its `packageManager` must be an exact
  release in a file already hashed. With `packageManager` set, Corepack runs that release, and a `devEngines` that
  disagrees stops it, or with `onFail` warns, so it can't change the release.
- Yarn hands every command to the release an rc file names: `yarn-path` in Yarn 1's `.yarnrc`, and `yarnPath` in
  `.yarnrc.yml`, which Yarn 1 reads beside every `.yarnrc` and Yarn 2 and later read alone. Yarn reads both in the
  folder it runs in and each folder above it, and resolves the path from the rc file's folder. For a Yarn project the
  module reads both in `path`, each folder above it and every tracked one under `path`, and adds the release to the
  inputs. The rc file must be tracked, the path must stay in the project with every symbolic link on its way followed (a
  link to a file or folder outside is an error), and the file it leads to must be tracked, since a release fetched at
  run time could change while the hash stays the same.
- Known limit: Yarn also reads rc files, and Corepack `package.json` files and a `.corepack.env`, above the checkout
  (the home folder, `/etc`, the runner's work folder), which cigen can't see, and untracked ones a step writes under
  `path` before Yarn runs. A hosted runner's fresh checkout has none; on a self-hosted runner, make sure no such file
  names a Yarn release.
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
  cache. A version file gets `check-latest: true` whatever it says, since it can hold a loose version by the time the
  job runs, and goes to `setup-node` only when the hash step's output is empty. A version cigen can't resolve (`lts/-1`,
  `stable`) is an error. `lts/-1` (the LTS line before the newest, as `setup-node` reads it) moves to another line
  whenever a new LTS line starts, so name the line instead: `lts/iron`, or its major version (`20`). `preinstalled` is the runner's Node, outside the hash.
- In a [`matrix:` job](/docs/jobs/#matrix), `version: '${{ matrix.node }}'` gives each instance its own Node. Each
  instance's hash resolves its own version, so a new 22.x release reruns only the `22` instance, and its `setup-node`
  installs the release its hash step resolved. A GitHub `strategy` matrix value (in a `github:` block) is known only
  when the job runs, so cigen can't resolve it, and refuses it: use a cigen `matrix:`.
- On CircleCI, Node comes from the job's image: a `node` or `cimg/node` image tagged with an exact version the pin
  takes in (`cimg/node:22.12.0` for `22`), never a tag that moves (`cimg/node:22`, `node:lts`). A digest pins the
  image, so its tag only has to match. The image is in the hash, so a new tag reruns the job.
- A frozen install and the cache need the lockfile; without one, set `install: false` and `cache: false`.

## What it adds to a job

The install is `npm ci`, `pnpm install --frozen-lockfile`, `yarn install --immutable` (Yarn 2 and later) or
`yarn install --frozen-lockfile` (Yarn 1), after `cd <path> &&` when `path` isn't `.`.

**GitHub Actions**:

1. pnpm: `pnpm/action-setup`, which installs the version `packageManager` names (with `package_json_file` when `path`
   isn't `.`). Yarn: a step that installs the pinned Corepack (below) and enables it. For Yarn 1 pinned in
   `.tool-versions`, the step also runs `corepack install --global yarn@<version>`, which makes that release the Yarn
   Corepack runs in a project without `packageManager`, and sets `COREPACK_ENABLE_AUTO_PIN=0`, so Corepack doesn't
   write `packageManager` into `package.json`.
2. `actions/setup-node`, with `node-version-file` or `node-version` (neither for `preinstalled`), and
   `package-manager-cache: false`: setup-node's own cache saves on every ref, and has no input to stop it.
3. With the cache, a step that asks the package manager where its cache is, as setup-node does (`npm config get cache`,
   `pnpm store path --silent`, `yarn cache dir` for Yarn 1, `yarn config get cacheFolder` for Yarn 2 and later, in
   `path`), and `actions/cache/restore` of that folder. The key names what setup-node's did: the OS, the architecture,
   the package manager and the lockfile's hash. A miss restores the newest cache for the same OS, architecture and
   package manager.
4. The install.
5. With the cache, `actions/cache/save`, when the restore missed, only on a `push`, `workflow_dispatch` or `schedule`
   run of `save_branch`, or the `closed` run of a pull request merged into it, as the `ruby` module's gem cache does.
   With `install: false` the job's own steps install, so the save comes after them.

A repository's GitHub cache holds 10 GB, and a pull request's entries count towards it though only that pull request can
restore them, so pull requests that each change a lockfile used to evict the default branch's entries. Now pull requests
restore `save_branch`'s cache and save nothing: a pull request's ref is `refs/pull/<n>/merge` and a merge queue's
`refs/heads/gh-readonly-queue/<branch>/…`, never `refs/heads/<save_branch>`. Unset, `save_branch` is the repository's
default branch (`github.event.repository.default_branch`); a branch you set is compared as written.
`save_branch: "*"` (quoted, since `*` alone is YAML syntax) lets every branch save, pull requests and merge groups
included, still never under `pull_request_target`, `issue_comment` or `workflow_run`; CircleCI refuses it, since every
branch saves there already. The first run after upgrading misses, since the key is new.

**CircleCI**: Node comes from the job's image. With a pinned version, the image must be `node` or `cimg/node` with a
tag that starts with that version (`cimg/node:22.11.0` for `22`), or generation fails and says what to change; any
other image needs `version: preinstalled`. Then:

1. pnpm and Yarn: a step that installs the pinned Corepack in `~/.corepack`, enables it in `~/.corepack/bin` and puts
   that on `PATH`. For pnpm it also sets the store to `~/.pnpm-store` (`npm_config_store_dir`, and
   `pnpm_config_store_dir` for pnpm 11). For Yarn 1 pinned in `.tool-versions`, it installs that release with
   `corepack install --global` and sets `COREPACK_ENABLE_AUTO_PIN=0`, as on GitHub.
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
`path` and in every folder above it, up to the project root, to the hash of every job that uses it: `package.json`, the
lockfiles (`package-lock.json`, `npm-shrinkwrap.json`, `pnpm-lock.yaml`, `yarn.lock`), `pnpm-workspace.yaml`, `.npmrc`,
`.yarnrc`, `.yarnrc.yml`, the pnpmfile (`.pnpmfile.cjs`, `.pnpmfile.mjs`), `.yarn/cache/**`, `.yarn/patches/**`,
`.yarn/plugins/**`, `.yarn/releases/**`, `patches/**`, `.nvmrc` and `.node-version`. It also adds every tracked
`package.json`, `.npmrc`, `.yarnrc`, `.yarnrc.yml` and `patches/**` under `path` (a step can run the package manager
inside a nested package), the version files it found (`engines.node` lives in `package.json`, already among them), the
`.tool-versions` that pins Yarn 1 when `packageManager` doesn't, and the files the config names at paths of its own: a
pnpmfile that `pnpmfile` names in `pnpm-workspace.yaml` or `.npmrc`, and Yarn's `yarnPath`, `plugins` paths,
`cacheFolder` and `patchFolder` in `.yarnrc.yml` (in those folders and in every tracked `.yarnrc.yml` under `path`), and
Yarn 1's `yarn-path` in `.yarnrc` (the same way, for Yarn only), each relative to the config's folder. One of those
outside the project is an error. Its parameters and the steps it adds go into the hash too, so a job reruns when either
changes.

It also adds the files the manifests point the install at, wherever they are in the project. Each path is relative to
the folder of the file that names it.

- **Patches:** pnpm's `patchedDependencies` (in `package.json`'s `pnpm` field or `pnpm-workspace.yaml`) and Yarn's
  `patch:` protocol (`patch:left-pad@npm%3A1.3.0#./fixes/left-pad.patch`), in dependencies, `resolutions`, npm's
  `overrides`, pnpm's `overrides` and catalogs. Yarn percent-encodes a patch's source and paths (`%3A` for `:`), and
  they're decoded; a patched `file:` source, or a patch of a patch, is followed. Yarn's `~/` means the Yarn project's
  root, which may be any folder above the manifest, so the patch is looked for in each. Yarn's built-in patches
  (`builtin<compat/...>`) come with Yarn.
- **Local tarballs and directories:** a `file:` tarball, or every tracked file in a `file:` directory (npm's bare
  `./lib` and `../lib` are `file:` too; a bare spec is a path when it starts with `.` (`.lib/pkg`, and `.` for the
  manifest's own folder), `/`, `~/` or a drive (`C:`), as npm reads it, so a tilde range such as `~1.2.3` is a registry
  range). pnpm and Yarn copy a `file:` directory in and npm links it; either way the job uses every file in it.
- **Linked packages:** a `link:` or `portal:` package's `package.json`. Its source is the job's `inputs`, as a workspace
  package's is, and its own lockfile and `patches/` aren't hashed, since the install that links it doesn't read them.
- **Yarn's `exec:` scripts**, which build a package.
- **What a local package points at:** a `file:`, `link:` or `portal:` package's own `package.json` is read the same way,
  so a patch or tarball it names is added too.
- **Packages through a tracked symbolic link:** a local package's path through a link git tracks
  (`link:packages/client-ts`, where `packages/client-ts` links to `../../packages/client-ts`) is read where the link
  leads, and the link itself is an input, so pointing it elsewhere reruns the job. A link is hashed with everything it
  reaches, so with `web/vendor -> ../packages` a change to any package there reruns the job. A link that leaves the
  project, is absolute or dangles makes the job run every time.

The manifests the install reads are read strictly: `package.json` in `path` and each folder above it, the workspace's
members under `path` (from `package.json`'s `workspaces` and `pnpm-workspace.yaml`'s `packages`), `pnpm-workspace.yaml`
in `path` and each folder above it, and the local packages they point at. In those, a path outside the project
(`/opt/lib`, `~/lib`, `../..` above the root, `$VAR`) is an error that says to move it in, and so is a `package.json`
that isn't valid JSON. Every other tracked `package.json` under `path` (a test fixture, an example) is read leniently:
what it points at in the project is added, and nothing in it is an error.

A file a strict manifest points at that git doesn't track (gitignored, or missing), or a reference cigen can't read,
can't be hashed, so the job runs every time, and the hash step says why in a warning. Commit the file to let the job
skip. One exception (unreleased, on main): a `file:`, `link:`, `portal:` or bare-path package in a folder git doesn't
track, inside a workspace member (`pnpm-workspace.yaml`'s `packages` or `package.json`'s `workspaces`), is that
member's build output, such as `"@x/api": "../../packages/api/dist"`. The job builds it from the member's sources, so
every tracked file of the member is hashed in its place, and a change to the member's sources reruns the job. A folder
in no listed member still makes the job run every time. Remote specs (versions and tags, `npm:` aliases, git and tarball URLs including `git+file:`, `workspace:`,
`catalog:`) are pinned by the lockfile, which is hashed already, so they add nothing.

A frozen install or the cache needs the lockfile, so without one the module refuses them. With `install: false` and
`cache: false` and no lockfile for the package manager in `path` or a folder above it (`package-lock.json` or
`npm-shrinkwrap.json` for npm), an install the job runs itself picks the dependencies' versions then, and a new release
of one changes nothing cigen hashes: a job that passed keeps skipping. `cigen validate` notes each such `path` (code
`lockfile_missing`), and `cigen explain` notes it beside the lockfile's line. Commit the lockfile,
or rely on a scheduled run (`triggers: schedules`), which runs every job. The note changes no hash.

## Pinned actions

The module writes `actions/setup-node`, `pnpm/action-setup`, `actions/cache/restore` and `actions/cache/save`, each
pinned to a full commit SHA with its release in a comment. The pins come from cigen's one table,
`src/actions/action.yml`, which Dependabot keeps current.
