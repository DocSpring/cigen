# `go` module

Installs Go at the version your project pins, downloads its modules, and caches the module and build caches. GitHub
Actions only, for now.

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

`**/*.go` covers Go's sources; a package can read more: `testdata/` folders, files `//go:embed` names, and assembly
(`.s`) and cgo (`.c`, `.h`) sources. Add those to `inputs` when the project has them
(`inputs: ['**/*.go', '**/testdata/**', '**/*.s', '**/*.c', '**/*.h']`).

## Parameters

| Parameter    | Default                                                                                                                                  | Meaning                                                                                                      |
| ------------ | ---------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ |
| `version`    | what `.go-version` in `path` or the nearest folder above it says, else the `toolchain` line of `go.work` or `go.mod`, else its `go` line | a Go release (`1.23.4`) or a line (`1.23`, `1.23.x`)                                                         |
| `install`    | `true`                                                                                                                                   | download the modules (`go mod download`)                                                                     |
| `cache`      | `true`                                                                                                                                   | cache the module cache (`GOMODCACHE`) and the build cache (`GOCACHE`)                                        |
| `test_cache` | `false`                                                                                                                                  | replay `go test` results the restored build cache holds (`ok (cached)`), rather than running the tests again |
| `path`       | `.`                                                                                                                                      | the directory holding `go.mod`                                                                               |

- The version comes from `version:`, else `.go-version` (its first line that isn't a comment) in `path` or the nearest
  folder above it, else the manifest the go command reads: `go.work` when there's one in `path` or a folder above it
  (workspace mode, unless `GOWORK` says otherwise), else `go.mod`. In the manifest the `toolchain` line wins over the
  `go` line. `.go-version` wins over the manifest because it names the Go to build with, while the `go` line names the
  oldest Go that may build the module.
- setup-go installs the release cigen resolved, then sets `GOTOOLCHAIN=local`, so the go command builds with that Go
  and never downloads the one a `toolchain` line names. A version older than the manifest's `go` line would fail every
  build, so it's an error when cigen loads the job.
- setup-go reads a `.go-version` it's given whole, as one version, so it gets the file only when the file holds the
  version alone; a `.go-version` with comments or more lines gets the version cigen read from it instead.
- A line (`go 1.23`, `1.23`, `1.23.x`) floats: the job's hash covers the newest stable release it takes in, from Go's
  release list (`https://go.dev/dl/?mode=json&include=all`), and the job installs that release. When Go 1.23.5 ships,
  a job on `1.23` reruns, and installs 1.23.5. A release (`go 1.23.4`, `toolchain go1.23.4`) doesn't float.
  Prereleases (`go 1.24rc1`) are refused for now.
- `go.work`'s `use` directives and the local targets of `replace` directives (`replace x => ../lib`) name folders the go
  command reads: their `go.mod` and `go.sum` are inputs. `go.mod` and `go.work` are read as the go command reads them,
  blocks opened without a space (`replace(`) included. A folder reached through a symbolic link git tracks counts as
  the folder the link leads to, and the link is an input too. A folder outside the repository, or reached through a
  link that leaves it, is an error.
- `GOWORK` in an `env:` block every step of the job runs with (the job's, or the `env:` of the job's, its workflow's or
  the top-level `github:` block) is read as the go command reads it: `off` turns workspace mode off, and
  `${{ github.workspace }}/<path>` names the workspace file, which counts as a found `go.work` does. Any other value is
  an error, since cigen can't tell which file it names. `GOWORK` set any other way, to `off` or `auto` too (in one
  step's `env:` unless it repeats that value, for one command, with `export`, through `$GITHUB_ENV`), or in a job
  without the module, makes the job run every time; so do `GOENV` or `-modfile=` in `GOFLAGS` naming a file that may be
  in the checkout, and `-modfile` on the go command line.
- `path` must be a folder, not a symbolic link or inside one: the error names the folder the link leads to.
- The build cache holds earlier `go test` results, which the go command replays when the test binary and the files
  and variables it saw the test read are unchanged. A test whose outcome hangs on anything else (a service, a tool on
  `PATH`, a file a subprocess reads, the network) would pass from the cache. So before the job's steps the module runs
  `go clean -testcache`, which expires every result saved before it while keeping the compiled packages: after the
  restore, and with `cache: false` too, where Go's default cache on a self-hosted runner lasts from job to job.
  `test_cache: true` keeps them, for tests that read only what the go command tracks.

## What it adds to a job

1. `actions/setup-go`, pinned to a commit, installing the release the hash step resolved the version to, with
   setup-go's own cache off. Without a hash step, or when the version couldn't be resolved (the hash is then used once,
   so the job runs), it gets the version as written, or the file it came from, which setup-go reads itself, with
   `check-latest`.
2. With the cache, a step that points `GOMODCACHE` and `GOCACHE` at a folder in the runner's temporary directory, and
   `actions/cache/restore` of it, keyed by the OS, the architecture, the Go that runs and the `go.sum` files (`path`'s,
   and in workspace mode `go.work.sum` and each workspace module's), falling back to the newest cache for the same Go.
3. Without `test_cache`, `GOFLAGS='' GOWORK=off go clean -testcache`, so no earlier `go test` result is replayed, from
   the restored cache or, with `cache: false`, Go's default one.
4. With `install`, `go mod download`, after `cd <path> &&` when `path` isn't `.`.
5. With the cache, after the job's own steps, `actions/cache/save`, when the restore missed and the steps passed, and
   only under a trigger that runs its own ref's code (`push`, `pull_request`, `merge_group`, `workflow_dispatch`,
   `schedule`). The build cache only fills while the job's steps build and test, so the save waits for them; the
   `python` module saves right after its install instead. setup-go's own cache saves under other triggers too, so the
   module doesn't use it.

## Inputs

The module adds `go.mod`, `go.sum` and `vendor/modules.txt` in `path`; `go.work`, `go.work.sum` and `.go-version` in
`path` and in each folder above it; the workspace file `GOWORK` names, with its `.sum` and `vendor/modules.txt`; the
`go.mod` and `go.sum` of each module the workspace uses and each local `replace` target; and the symbolic links on the
way to those. Its resolved parameters, its steps and the Go release its version resolves to go into the job's hash.

Not covered: the code of other modules in the repository (a workspace module's or a `replace` target's `.go` files;
only their `go.mod` and `go.sum` are inputs), the packages under `vendor/` (only `vendor/modules.txt`), `testdata/`,
embedded, assembly and cgo files, and Go settings outside the repository (`go env -w`, a `GOENV` file a step writes;
`GOFLAGS` and other variables the job sets in its `env:` are in its hash). Declare those in the job's `inputs`. A cgo
build also compiles and links with the runner image's C toolchain and libraries, which aren't hashed: a new runner
image doesn't rerun the job.
`cigen replay` hashes the Go version by name, without resolving it: Go's release list has no release dates.
