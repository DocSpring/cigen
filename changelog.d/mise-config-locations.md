### Skipping

- Jobs now hash every config mise reads: `.miserc.toml`, each environment's `mise.<env>.toml`, and those under
  `.config/mise/`, `.config/`, `mise/` and `.mise/`, `conf.d/` included
  ([#569](https://github.com/DocSpring/cigen/issues/569)). A mise monorepo task (`mise //server:install`) counts
  `server`'s configs and pins as if a step ran there, and so does `mise -C server`. A config that `MISE_CONFIG_FILE`
  or another of mise's config settings names counts too; one cigen can't place in the project makes the job run every
  time.
