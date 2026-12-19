### Skipping

- Jobs now hash `mise.lock`, `mise.local.toml` and `.mise.local.toml`, and the files a mise config's `[env]` loads
  (`_.file`, `_.source` and the directories `_.path` adds), wherever the config is
  ([#569](https://github.com/DocSpring/cigen/issues/569)). Before, editing one of them left the job skipping. A `_.file`
  or `_.source` cigen can't place in the project makes the job run every time; a `_.path` directory outside it is part
  of the machine and isn't hashed.
