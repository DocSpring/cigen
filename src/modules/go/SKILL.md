---
name: go
description: Set up Go and download a project's modules in a cigen job with `modules: [go]`. Use when a cigen job runs go build, go test, go vet or golangci-lint, instead of writing setup-go, download and cache steps by hand.
---

# The `go` module

Add `go` to the job's `modules:` instead of writing setup and cache steps:

```yaml
jobs:
  test:
    image: ubuntu-latest
    modules:
      - go
    inputs: ['**/*.go']
    steps:
      - run: go test ./...
```

- GitHub Actions only, for now.
- Pin Go in `go.mod` (the `toolchain` line, else the `go` line) or in `.go-version`, rather than with `version:`. A
  line (`go 1.23`) is fine: cigen resolves it to the newest release it takes in, and a new release reruns the job.
- A `.go-version` wins over `go.mod`, and must not be older than `go.mod`'s `go` line.
- Don't add a `go mod download` step; set `install: false` for a job that shouldn't download the modules.
- For a module that isn't at the repository root, set `path:` to its directory. A `go.work` in `path` or above it is
  read as the go command reads it.
- Don't add `go.mod`, `go.sum`, `go.work`, `go.work.sum`, `.go-version` or `vendor/modules.txt` to `inputs`: the
  module adds them, and those of the modules `go.work` uses and local `replace` targets. Declare the job's sources:
  `**/*.go`, and `testdata/` folders, `//go:embed` files, `.s`, `.c` and `.h` files where the project has them.
- To point the go command at another workspace file, set `GOWORK: ${{ github.workspace }}/<path>` in the job's `env:`
  (or its `github:` block's, or its workflow's): the module hashes that file. `GOWORK: off` turns workspace mode off.
  Don't set `GOWORK` (not even to `off` or `auto`) in one step's `env:` only, for one command, with `export` or through
  `$GITHUB_ENV`, or pass `-modfile`: the job then runs every time.
- Set `path:` to the module's folder itself, not a symbolic link to it.
- The module expires earlier `go test` results (restored, or in Go's default cache with `cache: false`), so every
  test runs when the job does. Set `test_cache: true` only when the tests read nothing but files and variables the
  go command tracks.
- Don't write `uses: actions/setup-go` or an `actions/cache` step for `GOMODCACHE` or `GOCACHE` beside the module.

Parameters: `version`, `install`, `cache`, `test_cache`, `path`. An unknown parameter is an error that names the
closest one.
