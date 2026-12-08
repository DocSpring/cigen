### Skipping

- In a sparse checkout, a file planning reads that the checkout left off the disk (a module's lockfile or version file,
  a script a step names) is read from git as the commit has it, rather than being an error. In a partial clone
  (`--filter=blob:none`) cigen fetches the blobs it needs from the promisor remote in one batch (a whole workspace's
  manifests at once), with the credentials git already has, or with `CIGEN_CHECKOUT_TOKEN` (sent only to an `https://`
  remote, as a header scoped to its URL, never written to `.git/config`). A file git can't give makes the hash a value
  used once, so the job runs.
- On GitHub Actions the checkout check accepts a skip-worktree file a sparse checkout left off the disk; one still on
  disk, and any assume-unchanged file, still make the hash a value used once.
- In a sparse checkout, a script a step names that the checkout left out still adds the toolchains its commands use; a
  tracked link whose target the checkout left out reads and hashes that target from git; and a left-out `.gitattributes`
  is fetched before hashing, so an eol change there moves the hash.
