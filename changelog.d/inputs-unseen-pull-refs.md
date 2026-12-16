### Skipping

- `docker pull`, `push`, `tag` and `manifest inspect` accept an image reference with a variable in double quotes
  (#806). Before, strict reading refused it as another command's directory option. A pull or tag by such a reference
  makes the job run every time unless everything after it is another pull, push, tag or inspect, or a literal `echo`,
  `printf`, `true` or `:`.
- A step's image reference made of the job's named command inputs (`docker run "example/ci:base-${BASE_TAG}"`) is
  filled in with the command's output when the job is hashed. The job reruns when that image moves (#806). So is a
  `FROM` that reads one through `--build-arg`.
