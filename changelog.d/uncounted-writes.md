### Skipping

- More writes count before a later step runs something (#512): `gh release download`, `gh run download` and
  `pip download` write files cigen can't list, and so does `actions/download-artifact` with `run-id`, `repository`,
  `github-token` or `pattern`, with no `name`, by a name no job this one needs uploads, or a third-party downloader
  (`dawidd6/action-download-artifact`). A
  build tool after an earlier step wrote a file it reads unasked (`make` after a `Makefile`, `go` after a `.go` file,
  `cargo` after a `.rs` file) makes the job always run. A cache restored into the project, and an artifact from a job
  this one needs, leave the job skipping: the docs now say a cache's key is taken as given.
- More downloads, checkouts and installs count as writes cigen can't list (#512): `gh repo clone`, `gh pr checkout`,
  `gh gist clone`, `gh repo fork --clone`, `pip install -t`, `aria2c`, `http --download`, `curl -K`, `svn checkout`,
  `export` and `switch`, `hg clone` and `pull`, `cargo vendor`, `cargo install --root`, `go get`, `go mod vendor`,
  `go work vendor`, `apt-get download`, `cmake --install --prefix` and `make install DESTDIR=`, after global options
  too (`hg -R r pull`) and with a short option in a cluster (`pip install -qt`, `curl -sK`).
- Extracting the archive a needed job uploaded as its artifact (`path: dist/app.tar.gz`, downloaded by that `name:`,
  then `tar xzf app.tar.gz` from the root) no longer makes the job always run (#512): its files come from a job whose
  hash is in this one's. Artifact names are compared as the literal names they become: `${{ matrix.os }}` put in from
  each combination GitHub runs the job with (`include` and `exclude` as GitHub reads them), and any other expression but
  `github.sha` and the run's numbers makes the download a write cigen can't list. So does a job outside the needed ones
  that uploads a name the download may take (in any case, any version, with `upload-artifact`, its sub-actions,
  `upload-pages-artifact` or any local action; a name from a matrix with `include`, `exclude` or values that aren't
  strings may be any), since a needed job may upload nothing, and another command naming the archive before
  it's extracted.
