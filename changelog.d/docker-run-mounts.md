### Skipping

- A container given part of the project (`docker run` or `create`, or `podman`, with `-v` or `--volume` of
  `$GITHUB_WORKSPACE`, `${{ github.workspace }}`, `./app`, or on CircleCI `~/project`) now hashes every file under the
  mounted folder or file, so editing a script the container runs makes the job run. It used to skip (#619). A mount
  whose source cigen can't place or that may hold the checkout (`/`, `$HOME`, a runner's work folder, a Windows
  drive, a `..` from outside the project, a committed link out of it), and `--volumes-from`, make the job always run.
- A Docker run or build inside a command substitution is read like one outside it: `CID=$(docker run -d …)`, or
  `IMG=$(docker build -q ci)`, which used to skip when its context changed. A `)` in quotes inside `$( )` no longer
  ends it early.

### Known limits

- Compose mounts, a job's `container:` volumes, service volumes, `docker://` action arguments, `docker cp`, `nerdctl`
  and a `docker run` inside `sh -c` aren't read yet: a job can skip when a file they hand the container changes.
  Declare those files in `inputs`.
