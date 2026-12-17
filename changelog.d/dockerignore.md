### Skipping

- A Docker build's `.dockerignore` narrows its context, so a file the build leaves out no longer reruns the job. cigen
  reads the file BuildKit uses: the Dockerfile's own (`<Dockerfile>.dockerignore`), else the context's. Only BuildKit
  reads the Dockerfile's own file, so a plain `docker build` that may run on the legacy builder leaves out only what
  the context's file leaves out too: use `docker buildx build` or set `DOCKER_BUILDKIT=1`. It reads plain
  paths, `*`, `?` and `**`. A `!` exception or any other form it doesn't read leaves the whole context counted, as
  before. `cigen explain` names the ignore file that narrowed each context, or the line it didn't read (#894).
