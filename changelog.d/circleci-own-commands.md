### Skipping

- On CircleCI, a step that calls one of the config's own commands (`.cigen/commands/`) no longer counts as a step that
  may have written anywhere outside the project. cigen reads the command's steps in turn, as before. Since 0.13.23 a
  later command given a variable (`docker login -u "$USER"`, `docker manifest inspect "$IMAGE"`) was refused after one.
  An orb step or a `restore_cache` inside the command still counts.
- A trusted step that copies or moves into the home folder (`mv /tmp/t/tool "$HOME/.local/bin/"`) no longer makes later
  project paths read as through a link it may have made. This holds on CircleCI's cloud executors and GitHub-hosted
  Linux runners, where cigen knows where the project is, and only for a literal path that doesn't hold the project.
- Fixes a false skip: a trusted step that copied a link into the bare home folder (`cp -a /tmp/t ~`) counted as writing
  outside the project. On CircleCI that folder holds the checkout (`~/project`), so a later path through the copied link
  wasn't refused. It now counts as a copy that may land anywhere.
