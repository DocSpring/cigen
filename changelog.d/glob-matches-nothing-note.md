### Config

- An include glob whose folder exists but that matches no file git tracks gets a note, code
  `input_glob_matches_nothing`, naming the job and the input (#519). `cigen validate` lists it and `cigen generate`
  prints it. It may be meant for files added later, so `validate --strict` doesn't fail on it.
