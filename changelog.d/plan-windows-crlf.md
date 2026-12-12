### Skipping

- The GitHub planner plans jobs on GitHub-hosted Windows images (`windows-latest`, `windows-20xx`, `windows-11-arm`).
  It hashes them with the runner's line-ending setting (`core.autocrlf=true`), so they skip without starting a runner,
  and the jobs they need can skip too. Self-hosted Windows runners, a GitHub matrix that mixes Windows with other
  systems, and Windows jobs that set `core.autocrlf` or `core.eol` themselves still check their own pass.
- `cigen generate` and `cigen validate` warn about a job under the planner whose GitHub matrix runs on more than one OS
  (`mixed_os_matrix`). Its entries share one pass, so each gets a runner on every push; a cigen `matrix:` plans each
  entry on its own.

### Upgrading

- A git config key set the same in two files (macOS runners set `filter.lfs.*` in their system and global config) is
  now hashed once, as git reads it. Each macOS job with an input under an LFS filter (or another filter set twice)
  hashes differently once, so it runs on its first push after the upgrade.
