### Skipping

- `pass_store: { s3 }` keeps `skip: planner` passes in an S3-compatible bucket you own (AWS S3, Cloudflare R2,
  MinIO), one object per pass under `<prefix><repository id>/`, so repositories sharing a bucket never read each
  other's. The planner reads with a read-only key in the repository's secrets (`CIGEN_S3_ACCESS_KEY_ID`,
  `CIGEN_S3_SECRET_ACCESS_KEY`), and needs no OIDC token. The gate names the environment holding the write key
  (`cigen-pass-write`, with `deployment: false`) and records only on a push to a trusted branch (the default branch,
  or `trusted_branches`), so a pull request never writes a pass `main` trusts. A pass is an object whose JSON names
  its own key. A bucket that's down, slow, failing or refusing, or a fork's pull request without keys, runs every job.
  Expire passes with a lifecycle rule: they expire 30 days after they were written, not after their last use.
