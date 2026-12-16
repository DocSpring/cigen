### Skipping

- The images a step's Docker build pulls are hashed by the digest their registry gives, as a `docker run`'s are (#808).
  That covers each `FROM`, `COPY --from` and `RUN --mount=…,from=` of the Dockerfile, so `FROM ci:latest` reruns the
  job when the tag moves. An earlier stage's name and `scratch` aren't looked up. `FROM ${BASE}` reads a global `ARG`'s
  literal default, or the literal value the build passes with `--build-arg`. Any other variable, and a Dockerfile from
  standard input, run the job every time. The `# syntax=` frontend image is looked up too.
- A named build context of the form `docker-image://<image>` is looked up in place of the name it replaces. Before, any
  named context made the job run every time, as other kinds still do.
- A compose file's `image:` entries are hashed the same way, and so is the `FROM` of each service's `build:`. Compose
  pulls a service's `image:` before it builds, so that tag is looked up unless the service's `pull_policy` is `build`
  or `never`. Every file compose merges is read together, so an override file's `pull_policy` applies.
