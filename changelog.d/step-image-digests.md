### Skipping

- A container a step starts with `docker run` or `docker create` (or `container run|create`, `podman`, `nerdctl`) now
  hashes its image by the digest its registry gives, as the job's own image does. Before, a step running
  `docker run ci:latest make test` had the same hash after `ci:latest` moved to a new image, so the job could skip on a
  pass from the old one (#807). A reference with a variable, or a run option cigen doesn't know, is refused under
  `strict_inputs`, and runs the job every time without it. When a `docker build` that surely ran earlier in the job
  tags the image, cigen doesn't look the tag up: the build's inputs cover it. A Dockerfile's `FROM` and a compose
  file's `image:` entries aren't resolved yet: pin those by digest (#808).
