### Config

- A `.star` file can register a service with `cigen.service(name, **keys)`, so its image can come from a file the
  project reads (`repo.read(".db-version")`) and the version is written once. A change to the file reruns the
  jobs whose `services` name it, and no other job. A service defined in YAML and a `.star` file is `defined_twice`.
