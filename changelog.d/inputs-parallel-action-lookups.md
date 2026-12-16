### Skipping

- cigen looks up the refs and files of actions from other repositories up to 8 at a time. A workflow with dozens of
  actions now resolves them all within the 10 seconds cigen gives these requests. Before, they ran one at a time, and
  past about 20 actions some jobs ran when they could have skipped.
