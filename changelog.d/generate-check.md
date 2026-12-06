### Upgrading

- `cigen generate` now removes the files it owns and no longer writes: a workflow in `.github/workflows/` or a
  `.circleci/config.yml` or `main.yml` whose header names this config, and any file in `.github/cigen/`. A file without
  cigen's header is never removed. Generated CircleCI configs now start with the same header as GitHub workflows, so
  regenerating changes their first lines.

### Commands

- `cigen generate --check` writes nothing and exits 1 when a generated file is changed, missing or an orphan, printing
  a diff of each changed file and the `cigen generate` command that fixes them. A file checked out with CRLF line
  endings matches. With `--format json` it prints `{fresh, stale: [{path, kind, diff}], fix, warnings}`, and
  `generate --format json` now lists the files it removed in `removed`.
