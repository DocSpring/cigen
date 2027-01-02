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

- Pin Ruby in `.ruby-version` (or a `ruby` line in `.tool-versions`) rather than with `version:`. `.ruby-version`,
  `.tool-versions` and `version:` together are fine when they all name the same Ruby; a mismatch is an error. On
  CircleCI, Ruby comes from the job's image: use a `cimg/ruby` image whose tag is an exact version within the pin
  (`cimg/ruby:3.4.1`, never `cimg/ruby:3.4`), or `version: preinstalled`.
- Nightly builds (`head`, `ruby-head`) and `system` are refused: they change under one name. Run nightly Ruby in a job
  without the module, and use `version: preinstalled` for the image's Ruby.
- The module runs `bundle install` with the lockfile frozen. Don't add an install step; set `install: false` and
  `cache: false` for a job that doesn't need gems.
- Gems with native extensions that need system libraries: install those in a step of the job's own, then put
  `- modules: [ruby]` after it, so `bundle install` runs once they're there.
- Choose Bundler groups with `without: [development]`, `with: [optional_group]` or `only: [default, test]`, not by
  setting `BUNDLE_WITHOUT`, `BUNDLE_WITH` or `BUNDLE_ONLY` yourself. `only` can't be combined with the other two.
- For a project that isn't at the repository root, set `path:` to the directory with its `Gemfile`.
- Don't add `Gemfile`, `Gemfile.lock` or `.ruby-version` to `inputs`: the module adds them. Declare the job's sources.
- Don't write `uses: ruby/setup-ruby` or a gem cache beside the module: it caches the gems itself, and saves them only
  where another branch or an untrusted trigger can't write them.
- Leave `save_branch` unset to save from the repository's default branch (on CircleCI, the config's `default_branch`), or set it to the branch
  your pushes merge into. On GitHub only it saves the cache, so pull requests restore its entries and never evict them
  from the repository's 10 GB cache. `save_branch: "*"` lets every branch save, as before (GitHub only).

Parameters: `version`, `install`, `cache`, `without`, `with`, `only`, `path`, `save_branch`. An unknown parameter is an
error that names the closest one.
