### Upgrading

- `cigen generate` now removes the files it owns and no longer writes: a workflow in `.github/workflows/` or a
  `.circleci/config.yml` or `main.yml` whose header names this config, and a script in `.github/cigen/` that carries
  cigen's marker line. A file without cigen's mark is never removed, and nothing behind a symlink is. Generated
  CircleCI configs now start with the same header as GitHub workflows, so regenerating changes their first lines.
- A generated file's `# Source:` line names the config by its path from the output directory, resolved through
  symlinks, so a config generated into another directory (`--config app/.cigen --output .`) now writes
  `# Source: app/.cigen`, and one outside it `# Source: ../<path>`. Where several configs share one output directory,
  regenerate each of them once after upgrading.

### Commands

- `cigen generate --check` writes nothing and exits 1 when a generated file is changed, missing or an orphan, printing
  a diff of each changed file and the `cigen generate` command that fixes them. A file checked out with CRLF line
  endings matches. With `--format json` it prints `{fresh, stale: [{path, kind, diff}], fix, warnings}`, and
  `generate --format json` now lists the files it removed in `removed`.
- New warning `symlink_not_followed`: `cigen generate` removes nothing in a symlinked `.github`, `.github/cigen`,
  `.github/workflows` or `.circleci`.
