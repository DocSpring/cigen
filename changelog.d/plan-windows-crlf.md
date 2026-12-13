### Skipping

- The GitHub planner plans jobs on GitHub-hosted Windows images (`windows-latest`, `windows-20xx`, `windows-11-arm`).
  It hashes them with the runner's line-ending setting (`core.autocrlf=true`), so they skip without starting a runner,
  and the jobs they need can skip too. Self-hosted Windows runners, runner groups and Windows jobs that set
  `core.autocrlf` or `core.eol` themselves still check their own pass.
- `cigen generate` and `cigen validate` warn about a job under the planner whose GitHub matrix runs on more than one OS
  (`mixed_os_matrix`). The planner leaves such a job out, so each entry gets a runner on every push; a cigen `matrix:`
  plans each entry on its own.

### Upgrading

- A git config key set in two files is now hashed once, at the value git reads. macOS runners set `filter.lfs.*` in
  their system and global config, and `actions/checkout` with `lfs: true` adds it to the repository's config on any
  OS. So each job with an input under an LFS filter (or another filter set twice) runs once after the upgrade.
- Each job on a GitHub-hosted Windows image under `skip: planner` runs once after the upgrade: its passes were recorded
  by its own pass check, under another key than the planner looks up.
