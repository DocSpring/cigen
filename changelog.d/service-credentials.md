### Config

- The `services` module takes `credentials: { username, password }` on a service, for an image in a private registry
  (#241). GitHub Actions gets the service's `credentials`, and CircleCI the image's `auth`. The password must name a
  secret: one `${{ }}` expression on GitHub, an environment variable (`$REGISTRY_PASSWORD`) on CircleCI. Credentials
  aren't in the job's hash, so changing or adding them doesn't rerun it.

### CircleCI

- A top-level service's `credentials` become the image's `auth`. They were dropped before. They're checked as the
  module's are, on both providers: only `username` and `password`, and a password that names a secret.
