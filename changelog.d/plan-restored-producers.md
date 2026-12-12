### Skipping

- `cigen replay` and the local `cigen plan` count a producer whose `artifacts:` every running job that needs it
  restores as able to skip, as the generated GitHub planner plans it. Replay's report says so ("skipped while `test`
  ran: they restore its `artifacts:` from its pass", `restored_while` in JSON).
