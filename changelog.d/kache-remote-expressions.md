### Config

- On GitHub, the `kache` remote's `bucket`, `region`, `endpoint` and `prefix` can each be exactly `${{ vars.NAME }}`
  or `${{ secrets.NAME }}`, and `remote.access_key_secret` and `remote.secret_key_secret` name the secrets holding
  the keys, for a repository that already keeps them under other names. `manifest_key` (with `remote`) sets
  kache-action's `manifest-key`. On CircleCI they're errors. With a remote, kache-action's Actions cache is off, so an
  empty bucket (a secret's on a fork's pull request) never falls back to one cache key that every job shares.
