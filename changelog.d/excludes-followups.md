### Config

- Config errors name the exact key they're about (`workflows.ci.jobs.check.inputs`, `input_groups.core`), not the job
  or the file around it. The `{ include, exclude }` mapping's errors name an unknown key, and say to write a list when
  `include` or `exclude` is one string. `1:` is now an error too: it used to be read as `exclude`.
- `cigen validate` says when an exclude matches files only ignoring case (globs are case-sensitive, so it removes
  nothing), and no longer calls a job's exclude that overlaps its group's a typo. A `!` glob in `unclaimed` or
  `cigen hash --pattern` no longer suggests the `{ include, exclude }` form, which only inputs have.

### Docs

- An exclude with no `/`, or only a trailing one, matches at any depth, as an include does: `exclude: ['docs']` also
  drops `src/app/docs/helper.rb`. The docs now say so, and recommend `/docs` or `docs/**`.
