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
  package, a `devEngines.packageManager` that doesn't name `yarn` at exactly the pinned release, and a `.corepack.env`.
- For a Yarn project, the file a `.yarnrc` `yarn-path` names (in the package's folder, a folder above it or a nested
  package) is an input, so a new release there reruns the job. A path outside the project, or a file git doesn't
  track, is an error. Before, only `.yarn/releases/**` was hashed.
- A `.tool-versions` Node or Yarn version that isn't a release (`system`, `ref:…`, `path:…`) is an error naming the
  file and line.
