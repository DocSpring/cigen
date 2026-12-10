### Skipping

- A compose command's services (`docker compose run`, `up` or `create`, `docker-compose`, `podman compose`) now hash
  the compose file and every project file it hands them: bind mounts, build contexts and Dockerfiles, `env_file`s, and
  `configs` and `secrets` files. Editing one used to skip the job (#632). A compose file cigen can't find or place,
  `include`, `extends` and a remote build context make the job always run.
- A job's GitHub `container:` and `services:` volumes and `-v` options, a top-level service's, a `docker://` action's
  `args` naming `/github/workspace`, `docker cp` into a container, `nerdctl`, and a `docker run` inside `sh -c` are read
  like `docker run`'s mounts. Each used to skip the job when the file it handed over changed (#636).
