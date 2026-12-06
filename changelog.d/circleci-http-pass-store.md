### CircleCI

- `pass_store: { url }` works on CircleCI: the setup job looks every planned job up in the HTTP pass-record store in
  one request with the pipeline's OpenID Connect token, and `cigen_gate` records the jobs that passed. Only a pipeline
  whose checkout and config both come from the default branch writes the passes every branch reads, so a branch can no
  longer make `main` skip, and a job rerun with SSH never records. Every way the store or the token can fail runs the jobs. S3 buckets aren't supported on
  CircleCI yet.
