### Skipping

- A job that extracts a needed job's artifact can skip when another job in the run uploads under the same name with
  `actions/upload-artifact` v4 or later and no `overwrite: true`: from v4 on, such an upload can't replace the
  artifact. The needed job's own upload must be certain to make it (v4 or later, no `if:` or `continue-on-error`,
  `if-no-files-found: error`), and the downloading job's `if` must not run it past a failed need.
- A local composite action in another job counts as uploading only by its own upload steps, read from the project when
  the job is hashed (also under a checkout's `path:`). Before, any local action made every same-run artifact
  untrusted.
