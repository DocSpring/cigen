### Skipping

- More writes count before a later step runs something (#512): `gh release download`, `gh run download` and
  `pip download` write files cigen can't list, and so does `actions/download-artifact` with `run-id`, `repository` or
  `github-token`, in a job that needs no other, or a third-party downloader (`dawidd6/action-download-artifact`). A
  build tool after an earlier step wrote a file it reads unasked (`make` after a `Makefile`, `go` after a `.go` file,
  `cargo` after a `.rs` file) makes the job always run. A cache restored into the project, and an artifact from a job
  this one needs, leave the job skipping: the docs now say a cache's key is taken as given.
