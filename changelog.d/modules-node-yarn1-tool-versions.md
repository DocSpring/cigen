### Config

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

### Known limits

- The node module can't see the Yarn rc files, `package.json` files and `.corepack.env` that Yarn and Corepack read
  above the checkout (the home folder, `/etc`, a runner's work folder). A hosted runner's fresh checkout has none; a
  self-hosted runner's can.
