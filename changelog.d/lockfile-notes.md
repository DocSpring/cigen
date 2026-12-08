### Commands

- `cigen validate` warns once for each lockfile a `rust`, `node` or `ruby` module would read and the project doesn't
  have, naming the jobs that use it (code `lockfile_missing`), and `cigen explain` gives the same note beside the
  lockfile's input line (`lockfile_notes` in its JSON). Without a lockfile the package manager picks the dependencies'
  versions when the job runs, so a dependency's new release changes no hash and a job that passed keeps skipping. The
  note says to commit the lockfile or rely on a scheduled run. Hashes and skips are unchanged.
