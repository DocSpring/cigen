### Config

- A `go` module (GitHub Actions; #448) installs Go at the version the project pins (`.go-version`, else the
  `toolchain` line, else the `go` line, of `go.work` or `go.mod`) with `actions/setup-go`, runs `go mod download`, and
  caches `GOMODCACHE` and `GOCACHE`, saved after the job's steps only under a trigger that runs its own ref's code. A
  Go line (`go 1.23`) is hashed as the newest release it takes in, from `go.dev/dl`, so a new release reruns the job.
  `go.mod`, `go.sum`, `go.work`, `go.work.sum` and those of the workspace's modules and local `replace` targets are
  inputs, read as the go command reads them (`replace(` without a space included), through tracked symbolic links,
  with `vendor/modules.txt` and the workspace file `GOWORK: ${{ github.workspace }}/<path>` names (in the job's `env:`
  or a `github:` block's). `GOWORK` set any other way (`off` and `auto` included, a step's `env:` unless it repeats the
  job's value), `GOWORK` in a job
  without the module, and `-modfile` on the go command line make the job run every time; a `path` that is a symbolic
  link is an error. A job with `toolchains: [go]` hashes no other toolchain's lockfiles. Earlier `go test` results in
  the build cache are expired (`go clean -testcache`, with `cache: false` too), so a test depending on what Go's test
  cache doesn't track runs again; `test_cache: true` replays them.
