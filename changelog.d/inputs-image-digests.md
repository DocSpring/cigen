### Skipping

- The images a step's Docker build pulls are hashed by the digest their registry gives, as a `docker run`'s are (#808).
  That covers each `FROM`, `COPY --from` and `RUN --mount=…,from=` of the Dockerfile, so `FROM ci:latest` reruns the
  job when the tag moves. An earlier stage's name and `scratch` aren't looked up. `FROM ${BASE}` reads a global `ARG`'s
  literal default, or the literal value the build passes with `--build-arg`. Any other variable, and a Dockerfile from
  standard input, run the job every time.
- A compose file's `image:` entries are hashed the same way, and so is the `FROM` of each service's `build:`. Compose
  pulls a service's `image:` before it builds, so that tag is looked up unless the service sets `pull_policy: build`
  or `never`.
