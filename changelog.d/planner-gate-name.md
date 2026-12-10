### Config

- A workflow's `planner: { gate_name }` names the check its gate reports under (GitHub's job `name:`), such as the
  required check it replaces, so branch protection needs no change when a project adopts `skip: planner`. The job's id
  stays `cigen_gate`. A required check matches by name in every workflow, ignoring case, so `cigen validate` refuses
  (`invalid_gate_name`) one at the top level, an expression, one with spaces at an end or invisible characters (control, zero-width and bidirectional characters, no-break spaces), one
  starting with `cigen_`, one two workflows share, and one any job of any workflow can report a check under: its
  generated id, its `name:` (`${{ }}` matching anything, a number as GitHub writes it), its GitHub matrix's `<name> (…)` checks or its stand-in's
  `<name> (skipped)`.
- A `planner:` key with no value (`runs_on:`, `checkout: null`) is refused rather than read as the default.

### Upgrading

- A workflow's own `planner:` sets only the keys it names; the rest come from the top-level `planner:`. A workflow that
  set only `checkout: sparse` used to drop back to `ubuntu-latest` instead of the top level's `runs_on`.
