### Skipping

- In a sparse checkout that left a `.gitattributes` out, an untracked `.gitattributes` on disk makes the hash a value
  used once, so the job runs, instead of being ignored.
- In a partial clone, a blob the remote won't serve makes only its own file unreadable, rather than every file fetched
  with it. cigen's fetches no longer start `git maintenance` in your repository.
