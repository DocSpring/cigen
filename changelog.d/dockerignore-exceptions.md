### Skipping

- A `.dockerignore` with `!` exceptions narrows its build's context: the last pattern that matches a file, or a folder
  holding it, decides, as in Docker. An allowlist (`*`, then `!app`) counts only what it names. It used to leave the
  whole context counted (#901).

### Docs

- The `label_env` section no longer says CircleCI has no `when_skipped` stand-in.
