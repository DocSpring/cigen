### Skipping

- A workflow with `skip: planner` and a `workflow_dispatch` trigger now declares the planner's `cigen_force` input
  (boolean, off by default) on that trigger, beside the workflow's own inputs. The planner always read it, but with the
  input undeclared, a manual run couldn't set it and actionlint rejected the workflow. A `cigen_force` the workflow
  declares itself is kept, and no workflow gains a trigger.
