### Skipping

- A job that builds a Docker image now hashes the build's context and its Dockerfile, so editing the Dockerfile or a
  file the image copies reruns it, where before only files its steps named did. This covers `docker build`,
  `docker buildx build`, `docker image build` and `docker builder build` (or `podman`) in a script, from every directory
  the step may be in, and `docker/build-push-action`, whose missing `context` or `.` is the whole project. `.dockerignore`
  isn't read, so every file under the context counts, and a Dockerfile's own `<Dockerfile>.dockerignore` is hashed. A build cigen can't read makes the job always run: a context or
  Dockerfile from a variable, an expression, a URL or a Git remote, one out of the project or not in it,
  `docker buildx bake`, compose builds, `--build-context` and the action's `build-contexts`.
- A variable in a `docker build` tag, build argument, label, platform, target, cache or progress option no longer makes
  the job always run (#552): `docker build -t "img:$GITHUB_SHA" .` can skip.
