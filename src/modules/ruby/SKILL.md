---
name: ruby
description: Set up Ruby, Bundler and a frozen bundle install in a cigen job with `modules: [ruby]`. Use when a cigen job runs ruby, bundle, rake or rspec, instead of writing setup-ruby, bundle install and gem cache steps by hand.
---

# The `ruby` module

Add `ruby` to the job's `modules:` instead of writing setup and install steps:

```yaml
jobs:
  test:
    modules: [ruby]
    inputs: ['app/**', 'lib/**', 'spec/**']
    steps:
      - run: bundle exec rspec
```

- Pin Ruby in `.ruby-version` (or a `ruby` line in `.tool-versions`) rather than with `version:`; setting both is an
  error. On CircleCI, Ruby comes from the job's image: use a `cimg/ruby:<version>` image that matches, or
  `version: preinstalled`.
- Nightly builds (`head`, `ruby-head`) are refused: they change under one name. Run them in a job without the module.
- The module runs `bundle install` with the lockfile frozen. Don't add an install step; set `install: false` and
  `cache: false` for a job that doesn't need gems.
- Leave groups out with `without: [development]`, not by setting `BUNDLE_WITHOUT` yourself.
- For a project that isn't at the repository root, set `path:` to the directory with its `Gemfile`.
- Don't add `Gemfile`, `Gemfile.lock` or `.ruby-version` to `inputs`: the module adds them. Declare the job's sources.
- Don't write `uses: ruby/setup-ruby` beside the module.

Parameters: `version`, `install`, `cache`, `without`, `path`. An unknown parameter is an error that names the closest
one.
