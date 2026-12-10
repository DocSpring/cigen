### Skipping

- A container given part of the project (`docker run` or `create`, or `podman`, with `-v`, `--volume` or
  `--mount type=bind` of `$GITHUB_WORKSPACE`, `${{ github.workspace }}`, `./app` or `$PWD`) now hashes every file under
  the mounted folder or file, so editing a script the container runs makes the job run. It used to skip (#619). A
  mount whose source cigen can't place, and `--volumes-from`, make the job always run.

### Known limits

- Compose mounts aren't read yet: a job whose compose service bind-mounts a project script or init file can skip when
  that file changes. Declare those files in `inputs`.
