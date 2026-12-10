---
name: kache
description: Cache a cigen job's Rust compiles with the kache build cache, `modules: [rust, kache]`. Use when a cigen job builds Rust and compile time matters, instead of writing kache-action or sccache steps by hand.
---

# The `kache` module

List `kache` after `rust` in the job's `modules:`:

```yaml
jobs:
  test:
    modules:
      - rust
      - kache
    inputs: ['src/**']
    steps:
      - run: cargo test
```

- It needs the `rust` module before it; listing it alone, or before `rust`, is an error.
- Only `save_branch` saves the store: unset, the repository's default branch on GitHub and `main` on CircleCI (set it
  there if your default branch is another). Other branches read its store, so a pull request starts warm but never
  writes what `save_branch` restores.
- Leave `version` unset unless you need a particular kache release: the module pins one.
- Don't add kache-action, `RUSTC_WRAPPER` or sccache steps beside it.
- Don't add `.kache.toml` to `inputs`: the module adds it.
- A cache never makes a job skip; a cold or broken cache only makes it slower.

- To share compiles through an S3-compatible bucket, set `remote: { bucket, region, endpoint, prefix }`. Never put
  keys in the config: they're the `KACHE_S3_ACCESS_KEY` and `KACHE_S3_SECRET_KEY` secrets. On GitHub, read-only keys
  go in repository secrets and write keys in the `kache-write` environment (deployment branches: `save_branch`), which
  the job names only on a push to `save_branch`. Don't set the job's own `github: { environment }` beside it.
- On GitHub, a remote value can be exactly `${{ vars.NAME }}` or `${{ secrets.NAME }}`, nothing longer. Secrets under
  other names go in `remote.access_key_secret` and `remote.secret_key_secret`; `manifest_key` (only with `remote`)
  sets kache-action's `manifest-key`, one per kind of build. CircleCI refuses all of these.
- Write keys named differently from the read keys: set both `remote.write_access_key_secret` and
  `remote.write_secret_key_secret`. Those secrets go **only** in the write environment, never in repository secrets,
  or every ref can write. CircleCI refuses them too.

Parameters: `version`, `save_branch`, `remote`, `write_environment`, `manifest_key`. An unknown parameter is an error
that names the closest one.
