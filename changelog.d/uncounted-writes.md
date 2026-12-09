### Skipping

- More writes count before a later step runs something (#512): `gh release download`, `gh run download` and
  `pip download` write files cigen can't list, and so does `actions/download-artifact` with `run-id`, `repository` or
  `github-token`, in a job that needs no other, or a third-party downloader (`dawidd6/action-download-artifact`). A
  build tool after an earlier step wrote a file it reads unasked (`make` after a `Makefile`, `go` after a `.go` file,
  `cargo` after a `.rs` file) makes the job always run. A cache restored into the project, and an artifact from a job
  this one needs, leave the job skipping: the docs now say a cache's key is taken as given.
- More downloads, checkouts and installs count as writes cigen can't list (#512): `gh repo clone`, `gh pr checkout`,
  `gh gist clone`, `pip install -t`, `aria2c`, `http --download`, `curl -K`, `svn checkout` and `export`, `hg clone`,
  `cargo vendor`, `cargo install --root`, `go get`, `go mod vendor`, `apt-get download`, `cmake --install --prefix`
  and `make install DESTDIR=`.
- Extracting an archive from an artifact this run's needed job uploaded (`path: ./`, then `tar xzf artifacts.tar.gz`)
  no longer makes the job always run (#512): its files come from a job whose hash is in this one's.
