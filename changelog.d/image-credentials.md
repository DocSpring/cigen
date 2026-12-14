### Config

- A job's own image can come from a private registry: `image: { name: <image>, credentials: { username, password } }`,
  or `image: { built_by: <job>, credentials }` for an image built in the workflow. CircleCI gets the login as the
  image's `auth`, GitHub Actions as the container's `credentials`. The password must name a secret, and the login
  stays out of the job's hash, so adding or rotating one reruns nothing.
