### Skipping

- A local composite action's `${{ inputs.X }}` takes the value the call gives in `with:`, or else the input's
  `default:`, when that value is literal, so a script a step names through an input is hashed (#649): an edit to
  `tools/a.sh` reruns a job whose action runs `${{ inputs.cmd }}` with `default: sh tools/a.sh`. A `run:` given an
  input whose value cigen can't know (an expression, or an input inside a larger expression) makes the job always run.
  An action called twice with different inputs is read for each call.
