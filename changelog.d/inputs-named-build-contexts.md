### Skipping

- A named build context that is a folder in the project (`--build-context lib=lib`, the action's `build-contexts`)
  is hashed instead of making the job run every time (#835). When the Dockerfile only copies literal paths from it
  (`COPY --from=lib crates/ /lib/crates/`), only those paths count, so a change to `lib/fixtures/` keeps the hash.
  Any other use of the name hashes the whole folder.
