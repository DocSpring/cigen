### Skipping

- `docker pull`, `push`, `tag` and `manifest inspect` accept an image reference with a variable in double quotes
  (#806). Before, strict reading refused it as another command's directory option. A pull or tag by such a reference
  makes the job run every time when anything later in the job may run an image. That covers a later command or step
  that names `docker`, `podman`, `nerdctl`, `compose` or `buildx`, and a file a later step runs that does.
- A step's image reference made of the job's named command inputs (`docker run "example/ci:base-${BASE_TAG}"`) is
  filled in with the command's output when the job is hashed. The job reruns when that image moves (#806). So is a
  `FROM` that reads one through `--build-arg`.
