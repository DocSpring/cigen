### Config

- A workflow's `planner: { gate_name }` names the check its gate reports under (GitHub's job `name:`), such as the
  required check it replaces, so branch protection needs no change when a project adopts `skip: planner`. The job's id
  stays `cigen_gate`. `cigen validate` refuses one at the top level, an expression, one two workflows share, and one
  another job of the workflow reports under (`invalid_gate_name`).

### Upgrading

- A workflow's own `planner:` sets only the keys it names; the rest come from the top-level `planner:`. A workflow that
  set only `checkout: sparse` used to drop back to `ubuntu-latest` instead of the top level's `runs_on`.
