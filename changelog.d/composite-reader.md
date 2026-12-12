### Skipping

- cigen reads each step of a local composite action as a step of the job. A `run:` that makes a job step always run,
  such as `curl -fsSL https://example.com/i.sh | sh` or a download to `~/.npmrc`, now does the same inside an action.
  Before, only the action's files were hashed, so a job could skip while its action fetched something new. The error
  names the action's file and step. `${{ inputs.<name> }}` reads as the caller's literal `with:` value or the input's
  literal default (#722).
- `git submodule update --remote` makes the job always run, even with `strict_inputs: false`: it may move a
  submodule past its pin, to a commit nothing in the commit holds. So does a `git submodule foreach` whose command can
  move one (`git pull`, `git checkout main`). Other `foreach` commands (`git clean -ffdx`, `git lfs pull`) are set
  aside as before.
- A job counts every submodule's pin when it runs `git submodule` after git's global options too
  (`git -c protocol.file.allow=always submodule update --init`).

### Known limits

- A remote composite action's steps aren't read: it's hashed by its commit alone.
