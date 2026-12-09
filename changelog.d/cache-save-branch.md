### Upgrading

- On GitHub Actions the `rust`, `node`, `ruby`, `python`, `playwright` and `kache` modules now save their caches only on
  a `push`, `workflow_dispatch` or `schedule` run of `save_branch`, or the `closed` run of a pull request merged into
  it; every other ref restores what it saved. Unset, `save_branch` is the repository's default branch on GitHub and
  `main` on CircleCI, which has no value for the default branch: there, set it if your default branch is another, or the
  `ruby`, `playwright` and `kache` modules never restore another branch's cache. Set `save_branch` if your pull requests
  merge into another branch, or `save_branch: "*"` to let every branch save on GitHub as before (CircleCI refuses it).
  The `node` module's GitHub cache has a new key, so its first run misses, and every job that uses one of these modules
  reruns once, on GitHub Actions and CircleCI alike, since `save_branch` is in each job's hash.

### GitHub Actions

- Module caches save only on `save_branch`, under a trigger that runs its own ref's code (#493). A repository's cache
  holds 10 GB, and pull requests that each changed a lockfile used to fill it with entries only they could restore,
  evicting the default branch's. Now a pull request or a merge group restores `save_branch`'s cache and saves nothing.
- The `node` module turns setup-node's own cache off, since it saves on every ref with no input to stop it, and caches
  the same folder with `actions/cache/restore` and `actions/cache/save`, keyed as setup-node keyed it (the OS, the
  architecture, the package manager and the lockfile), falling back to the newest cache for the same package manager.
- The `rust` module sets rust-cache's `save-if`. The `playwright` module's browser cache is restored before the install
  and saved after it, and its `.deb` cache saves only under a trusted trigger too.
