### Skipping

- `validate` and `generate` note a job that pins `actions/upload-artifact` to a commit cigen's list of its releases
  doesn't hold, such as a newer release a Renovate bump brings in. cigen reads such a commit as a release before v4, so a
  job that downloads the artifact may always run. The note says to update cigen or pin a tag, and `--strict` doesn't
  fail on it.
