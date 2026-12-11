### Config

- A `.star` file's evaluation may hold 128 MiB, and no single step may take the evaluator past 256 MiB (#656):
  `"x" * 1000000000` and the like fail with a `starlark_error` at the file and line, never a crash; so does a
  `repo.read` of a file over about 120 MiB. Values nested as deep as the tick budget allows print without overflowing
  the evaluator's stack, and a panic in the evaluator is reported as a `starlark_error`, not as an evaluator that
  stopped answering.
