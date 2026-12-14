### Skipping

- A job that reads a mixed-OS matrix job's `needs` context with spaces in the expression (`toJSON( needs )`,
  `needs . test . result`) or passes `needs` whole now leaves the matrix whole, as one without spaces does. Splitting
  it would have changed what such a job reads, such as an alls-green check's result.
- A mixed-OS GitHub matrix with a part that has a step cigen can't read, such as a multi-command `run:` with no
  `shell` on Windows, stays whole with a `mixed_os_matrix` warning, where generating failed.

### Docs

- The homepage, README and roadmap list shallow checkouts and the local clone for self-hosted GitHub runners as built,
  and the README describes `cigen analyze` as built.
