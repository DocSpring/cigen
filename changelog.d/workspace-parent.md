### Skipping

- A download to a path above the workspace root (`curl -o "$GITHUB_WORKSPACE/../.npmrc" URL`, or the same with
  `${{ github.workspace }}/..`) makes the job always run, as a download to `../.npmrc` does. So does an action input
  whose default is such a path. Before, the job could skip after what the URL served changed (#731).
- `git submodule foreach` counts its command as leaving the submodules at their pins only when it's a git subcommand
  known to: `status`, `fetch`, `clean`, `reflog`, `repack`, `prune`, `tag -l` and the like, a `branch` without `-f`,
  `-m` or `-c`, or a `checkout`, `reset` or `restore` with no ref. Any other command makes the job always run, such as
  `git cherry-pick`, `git branch -f`, `git update-ref`, `git checkout origin/main -- .` or `git lfs migrate`, and so
  does a list joined by a lone `&`.
