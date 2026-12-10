### GitHub Actions

- The kache module's `remote` takes `write_access_key_secret` and `write_secret_key_secret`, for write keys stored in the
  write environment under names of their own (such as `KACHE_RW_ACCESS_KEY_ID` beside a read-only repository secret
  `KACHE_RO_ACCESS_KEY_ID`). Each key goes to kache-action as one expression,
  `${{ secrets.<write name> || secrets.<read name> }}`, so only a push to `save_branch`, the one job that names the
  environment, gets the write keys. Set both or neither; a write name equal to its read name, one with
  `write_environment: null`, and either on CircleCI are errors. Store the write secrets only in the environment, never
  as repository secrets. The names are in the job's hash.
