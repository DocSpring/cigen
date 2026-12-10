### Skipping

- A compose command's services (`docker compose run`, `up`, `create`, `watch` or `build`, `docker-compose`,
  `podman compose`, `podman-compose`, `nerdctl compose`) now hash the compose file and every project file it hands
  them: bind mounts, local bind volumes, build contexts and Dockerfiles, `env_file`s, `configs` and `secrets` files,
  `run`'s own `-v`, and the `.env` and `--env-file` files that fill its variables. Editing one used to skip the job
  (#632). Compose builds are read too, where they used to make the job always run. `COMPOSE_FILE` and
  `COMPOSE_ENV_FILES` are read from a literal in `env:` (a CircleCI job's `environment`, its first docker image's and its executor's too); set anywhere else, and with a compose file cigen can't find or place, `include`, `extends` or a
  remote build context, the job always runs.
- A job's GitHub `container:` and `services:` volumes and `-v` options, a top-level service's, a `docker://` action's
  `args` naming `/github/workspace`, `docker cp` into a container, `nerdctl run`, `create` and `cp`, and a `docker run`
  inside `sh -c` (past options such as `-o pipefail`) are read like `docker run`'s mounts, past each tool's global
  options. Each used to skip the job when the file it handed over changed (#636).
- A CircleCI job's `circleci: { environment }` is now checked like its `env:`: a shell variable such as `BASH_ENV`
  set there makes the job always run, as it does in `env:`.
