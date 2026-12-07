### Upgrading

- Generated GitHub jobs no longer get the "Prepare Node runtime for actions" step, which ran only under `act`. If you
  run your workflows with `act` on job images without Node, set `act: { node: true }` at the top level to keep it. The
  step now installs only Node, no longer `protoc` (#34).

### Config

- `act: { node: true }` asks for a step that installs Node for actions under `act`, in each GitHub job whose actions
  need it (#34).
