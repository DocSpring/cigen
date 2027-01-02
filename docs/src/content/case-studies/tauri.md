---
title: Tauri
description: Tauri's 14 CI workflows ported to one cigen config of 531 lines in place of 967. The modules replace 83 setup steps written out by hand, and two of Tauri's path filters miss Rust code their jobs build. On pushes to dev, cigen would have run 468 to 550 fewer of 3,400 job runs over 100 commits.
project: tauri-apps/tauri
repository: https://github.com/tauri-apps/tauri
commit: 3da58562fd5bf671610d2d71d169665b44710498
studied: 2026-12-27
draft: true
---

Tauri builds desktop and mobile apps from a web frontend and a Rust backend. One repository holds the `tauri` crate and
the crates it builds on, the CLI (as a Rust crate and as an npm package), the bundler, the JavaScript API package, an
example app and its end-to-end tests. Its CI tests the core crates on five targets, the CLI on four, and the example
app on Linux, Windows, macOS, Android and iOS. Format, lint, audit and supply-chain checks run beside them.

We ported 14 of Tauri's workflows to one cigen config, without changing Tauri, and replayed 100 commits of its history
with cigen 0.13.41. What we found:

- **One file in place of 14.** The 14 workflows are 1,336 lines, 967 of them neither blank nor a comment. The port is
  569 lines, 531 of them code, and that includes the scheduled audit, supply-chain and Xcode runs.
- **No setup steps written out by hand.** Tauri's workflows check out the repository 21 times. They install a Rust
  toolchain 13 times, cache Rust builds 10 times, and set up Node, corepack and pnpm 32 times. Six jobs install
  WebKitGTK and other Linux packages with `apt-get`, and one installs Deno. In the port, the `rust`, `node`, `apt` and
  `deno` modules bring those steps, and each job lists them as `- modules: all`. The `apt` module also caches the
  packages' `.deb` files, which Tauri's jobs download again on every run.
- **Matrices as lists.** Tauri's `test-core` builds its matrix from `platform` and `features` axes, then shapes each
  command with `&&` and `||` expressions. The port lists the ten entries it runs, each with the values its commands
  need.
- **Inputs the filters miss.** On pull requests Tauri's path filters choose what runs. Two of them miss Rust code their
  job builds, and across the 100 commits they skipped a job 85 times when a file it reads had changed.
- **Fewer runs on `dev`.** Pushes to `dev` run most of Tauri's tests with no filter. Over the same commits, cigen would
  have run 2,641 of those 3,400 job runs, where Tauri ran 3,109.

## How Tauri decides what runs

Each workflow has its own triggers. On pull requests, `paths:` filters decide which workflows start:
`test-core.yml` runs when `crates/**` changes, minus the CLI, the bundler and three other crates, and `test-cli-js.yml`
runs when `packages/cli/**` or the app templates change. On pushes to `dev`, the test workflows have no filter, so
`test-core`, `clippy`, `test-cli-rs`, `test-bundler`, `test-cli-js` and the end-to-end tests run on every commit.

Some filters name less than their job reads:

- **The Node CLI's tests miss the Rust CLI.** `packages/cli` is the npm build of Tauri's CLI. Its `Cargo.toml` depends
  on `crates/tauri-cli` by path, and `pnpm build:debug` compiles that crate with napi. The filter lists `packages/cli/**`
  and `crates/tauri-cli/templates/app/**`, so a change to the CLI's Rust code, the bundler or `Cargo.lock` doesn't run
  it. In the 100 commits that happened 53 times. In the port, `test-cli-js` extends the `cli` template, which names
  the CLI and every crate it builds on, and the job ran on all 53.
- **The Android build misses the code it builds.** `test-android.yml` installs the CLI from `crates/tauri-cli`, builds
  `packages/api`, and builds the example app for Android, which compiles `crates/tauri`. Its filter lists only the
  mobile code: the Android templates, the CLI's mobile module and the Android parts of `crates/tauri`. It skipped 32
  commits that changed `crates/tauri/src` or `packages/api`.
- **The schema check misses part of its generator.** The generator's `build.rs` writes the capability, permission and
  scope schemas from `tauri_utils::acl`, but the filter names only `crates/tauri-utils/src/config.rs` of that crate. No
  commit in the 100 changed the ACL code alone, so this one never came up.

cigen reads what each job builds from the job's steps and modules, so its inputs are wider than these filters. That
costs runs as well. `test-api-e2e` builds the example app, the CLI and the API package, so in the port it reads all of
them and runs on most commits, where its filter runs it on 23.

## The same CI with cigen

The port is one file. Four templates hold the inputs the jobs share: `core` (the crates `tauri` builds on, by Cargo's
path dependencies), `cli` (the CLI and its crates), `js` (the workspace's manifests and lockfile) and `e2e` (the API
package, the example app and the plugin crate). The `rust` module installs each job's toolchain and targets and
caches `target/`. The `node` module installs Node, enables corepack and runs `pnpm install`. The `apt` module installs
each job's Linux packages, and the `deno` module installs Deno on the Xcode script's jobs.

Two settings match Tauri's own CI. `default_branch: dev` makes pull requests reuse the passes recorded on `dev`, Tauri's
default branch. The jobs Tauri runs only on pull requests set `triggers: { pull_requests: true, manual: true }`.

```yaml
# .cigen/config.yml
provider: github

default_branch: dev

github:
  runner_labels:
    macos-latest: macos-arm64

templates:
  rust:
    env:
      RUST_BACKTRACE: '1'
      CARGO_PROFILE_DEV_DEBUG: '0'
    github:
      defaults: { run: { shell: bash } }
  # The crates `tauri` builds on, by Cargo's path dependencies.
  core:
    inputs: &core
      - Cargo.toml
      - /Cargo.lock
      - /.cargo
      - /crates/tauri
      - /crates/tauri-build
      - /crates/tauri-codegen
      - /crates/tauri-macros
      - /crates/tauri-runtime
      - /crates/tauri-runtime-wry
      - /crates/tauri-utils
  # The CLI and what it builds on.
  cli:
    inputs: &cli
      - Cargo.toml
      - /Cargo.lock
      - /.cargo
      - /crates/tauri-cli
      - /crates/tauri-bundler
      - /crates/tauri-macos-sign
      - /crates/tauri-utils
  js:
    inputs: &js [/package.json, /pnpm-lock.yaml, /pnpm-workspace.yaml]
  # Everything the end-to-end apps build from: the API package, the CLI, the example app and the core crates. Their
  # pnpm scripts reach packages/cli/tauri.js, which cigen can't read, so those jobs set `strict_inputs: false`: the
  # script runs tauri's own CLI, built from these inputs, and nothing in tauri writes $GITHUB_ENV or $GITHUB_PATH.
  e2e:
    inputs: [/packages, /examples/api, /crates/tauri-plugin]
  # Jobs that run in CI and again on a schedule; their steps are the commands of the same names.
  audit-rust:
    inputs: [Cargo.lock, Cargo.toml, /.cargo/audit.toml]
    modules:
      - rust: { cache: false, tools: [cargo-audit] }
  audit-js:
    inputs: [package.json, pnpm-lock.yaml, /pnpm-workspace.yaml]
    modules:
      - node: { version: lts/*, install: false }
  cargo-vet:
    github: { name: check rust dependencies with cargo vet }
    inputs: [Cargo.lock, Cargo.toml, /supply-chain]
    modules:
      - rust: { cache: false, tools: [cargo-vet@0.9.1] }

commands:
  audit-rust:
    steps:
      - name: Human-readable report
        run: cargo audit --format terminal
  audit-js:
    steps:
      - run: pnpm audit
  cargo-vet:
    steps:
      - name: Provide audit suggestions
        run: cargo vet suggest
  ndk:
    steps:
      - name: use the preinstalled NDK
        shell: bash
        trust_inputs: points NDK_HOME at the runner's own NDK, outside the project
        run: echo "NDK_HOME=$ANDROID_NDK_LATEST_HOME" >> "$GITHUB_ENV"
      - uses: actions/setup-java@v5
        with: { distribution: temurin, java-version: 25, cache: gradle }

workflows:
  ci:
    skip: planner
    triggers:
      pushes: [dev]
      pull_requests: true
      manual: true
    github:
      permissions: { contents: read }
      concurrency:
        group: ${{ github.workflow }}-${{ github.ref }}
        cancel-in-progress: true
    jobs:
      test-core:
        extends: [rust, core]
        inputs: [/crates/tests/acl, /crates/tauri-plugin, /examples]
        image: ${{ matrix.os }}
        # `utils` and `wry` are what tauri-utils and tauri-runtime-wry run, `tauri` what tauri runs; `full` runs the ACL
        # tests and the examples.
        matrix:
          - {
              target: x86_64-pc-windows-msvc,
              os: windows-latest,
              cargo: cargo,
              args: --no-default-features,
              utils: test,
              tauri: check,
              full: false,
            }
          - {
              target: x86_64-pc-windows-msvc,
              os: windows-latest,
              cargo: cargo,
              args: --all-features,
              utils: test,
              tauri: test,
              full: true,
            }
          - {
              target: x86_64-unknown-linux-gnu,
              os: ubuntu-latest,
              cargo: cargo,
              args: --no-default-features,
              utils: test,
              tauri: check,
              full: false,
            }
          - {
              target: x86_64-unknown-linux-gnu,
              os: ubuntu-latest,
              cargo: cargo,
              args: --all-features,
              utils: test,
              tauri: test,
              full: true,
            }
          - {
              target: aarch64-apple-darwin,
              os: macos-latest,
              cargo: cargo,
              args: --no-default-features,
              utils: test,
              tauri: check,
              full: false,
            }
          - {
              target: aarch64-apple-darwin,
              os: macos-latest,
              cargo: cargo,
              args: --all-features,
              utils: test,
              tauri: test,
              full: true,
            }
          - {
              target: aarch64-apple-ios,
              os: macos-latest,
              cargo: cargo,
              args: --no-default-features,
              utils: build --lib --bins --tests,
              tauri: check,
              full: false,
            }
          - {
              target: aarch64-apple-ios,
              os: macos-latest,
              cargo: cargo,
              args: --all-features,
              utils: build --lib --bins --tests,
              tauri: build,
              full: false,
            }
          - {
              target: aarch64-linux-android,
              os: ubuntu-latest,
              cargo: cross,
              args: --no-default-features,
              utils: build --lib --bins --tests,
              tauri: check,
              full: false,
            }
          - {
              target: aarch64-linux-android,
              os: ubuntu-latest,
              cargo: cross,
              args: --all-features,
              utils: build --lib --bins --tests,
              tauri: build,
              full: false,
            }
        env:
          CROSS_REV: 51f46f296253d8122c927c5bb933e3c4f27cc317
        modules:
          - rust: { toolchain: '1.92', targets: ['${{ matrix.target }}'] }
          - apt: { packages: [webkit2gtk-4.1, libayatana-appindicator3-dev] }
        steps:
          - modules: all
          # `cross` is built from a pinned git revision, cached on its own.
          - name: restore cross
            if: matrix.cargo == 'cross'
            id: cross-cache
            uses: actions/cache@v4
            with:
              path: ~/.cross
              key: cross-${{ runner.os }}-51f46f296253d8122c927c5bb933e3c4f27cc317
          - name: install cross
            trust_inputs: installs cross at a pinned git revision, outside the project
            if: matrix.cargo == 'cross' && steps.cross-cache.outputs.cache-hit != 'true'
            run: cargo install cross --git https://github.com/cross-rs/cross --rev "$CROSS_REV" --locked --root "$HOME/.cross"
          - name: add cross to PATH
            if: matrix.cargo == 'cross'
            run: echo "$HOME/.cross/bin" >> "$GITHUB_PATH"
          - name: test tauri-utils
            run: ${{ matrix.cargo }} ${{ matrix.utils }} --target ${{ matrix.target }} ${{ matrix.args }} --manifest-path crates/tauri-utils/Cargo.toml
          - name: run acl-tests
            if: matrix.full
            run: cargo test --target ${{ matrix.target }} ${{ matrix.args }} --manifest-path crates/tests/acl/Cargo.toml
          - name: test tauri
            run: ${{ matrix.cargo }} ${{ matrix.tauri }} --target ${{ matrix.target }} ${{ matrix.args }} --manifest-path crates/tauri/Cargo.toml
          - name: test tauri-runtime-wry
            run: ${{ matrix.cargo }} ${{ matrix.utils }} --target ${{ matrix.target }} ${{ matrix.args }} --manifest-path crates/tauri-runtime-wry/Cargo.toml
          - name: test tauri examples
            if: matrix.full
            run: |
              cargo test --target ${{ matrix.target }} ${{ matrix.args }} --examples --manifest-path crates/tauri/Cargo.toml
              cargo test --target ${{ matrix.target }} ${{ matrix.args }} --manifest-path examples/api/src-tauri/Cargo.toml

      clippy:
        extends: rust
        inputs:
          [Cargo.toml, /Cargo.lock, /.cargo, /crates, /examples/api/src-tauri]
        image: ${{ matrix.os }}
        matrix:
          - {
              target: x86_64-pc-windows-msvc,
              os: windows-latest,
              cargo: cargo,
              include: '',
            }
          - {
              target: x86_64-unknown-linux-gnu,
              os: ubuntu-latest,
              cargo: cargo,
              include: '',
            }
          - {
              target: aarch64-apple-darwin,
              os: macos-latest,
              cargo: cargo,
              include: '',
            }
          - {
              target: aarch64-apple-ios,
              os: macos-latest,
              cargo: cargo,
              include: '--package api ',
            }
          - {
              target: aarch64-linux-android,
              os: ubuntu-latest,
              cargo: cross,
              include: '--package api ',
            }
        modules:
          - rust: { components: [clippy], targets: ['${{ matrix.target }}'] }
          - apt:
              {
                packages:
                  [libgtk-3-dev, webkit2gtk-4.1, libayatana-appindicator3-dev],
              }
        steps:
          - modules: all
          - name: Install cross
            if: matrix.cargo == 'cross'
            uses: taiki-e/install-action@v2
            with: { tool: cross@0.2.5 }
          - run: ${{ matrix.cargo }} clippy --target ${{ matrix.target }} ${{ matrix.include }}--all-targets --all-features -- -D warnings

      test-cli-rs:
        extends: [rust, cli]
        image: ${{ matrix.os }}
        matrix:
          - { target: x86_64-pc-windows-msvc, os: windows-latest, args: '' }
          - {
              target: aarch64-pc-windows-msvc,
              os: windows-latest,
              args: --no-default-features --features native-tls-vendored,
            }
          - { target: x86_64-unknown-linux-gnu, os: ubuntu-latest, args: '' }
          - { target: x86_64-apple-darwin, os: macos-latest, args: '' }
        modules:
          - rust: { toolchain: '1.92', targets: ['${{ matrix.target }}'] }
          - apt:
              {
                packages:
                  [
                    libgtk-3-dev,
                    webkit2gtk-4.1,
                    libayatana-appindicator3-dev,
                    librsvg2-dev,
                  ],
              }
        steps:
          - modules: all
          - name: test CLI
            run: cargo test --manifest-path ./crates/tauri-cli/Cargo.toml ${{ matrix.args }}

      test-cli-js:
        extends: [rust, cli, js]
        inputs: [/packages/cli]
        image: ${{ matrix.os }}
        matrix:
          os: [ubuntu-latest, macos-latest, windows-latest]
        modules:
          - rust: { toolchain: '1.92' }
          - node: { version: lts/* }
          - apt:
              {
                packages:
                  [webkit2gtk-4.1, libayatana-appindicator3-dev, librsvg2-dev],
              }
        steps:
          - modules: all
          - name: test
            timeout-minutes: 30
            working-directory: packages/cli
            run: |
              pnpm build:debug
              pnpm test

      test-bundler:
        extends: rust
        inputs:
          [
            Cargo.toml,
            /Cargo.lock,
            /.cargo,
            /crates/tauri-bundler,
            /crates/tauri-utils,
            /crates/tauri-macos-sign,
          ]
        image: ${{ matrix.os }}
        matrix:
          os: [ubuntu-latest, macos-latest, windows-latest]
        modules:
          - rust: { toolchain: '1.92' }
        steps:
          - modules: all
          - name: test
            run: cargo test --manifest-path ./crates/tauri-bundler/Cargo.toml

      test-android:
        triggers: { pull_requests: true, manual: true } # as in tauri: pull requests only
        extends: [rust, core, cli, js]
        # It builds the API package and the example app, and installs the CLI from crates/tauri-cli: it never uses
        # packages/cli or packages/api-e2e.
        inputs: [/packages/api, /examples/api, /crates/tauri-plugin]
        strict_inputs: false # the example's pnpm scripts reach tauri's CLI script; see the e2e template
        image: ${{ matrix.os }}
        matrix:
          os: [ubuntu-latest, macos-latest, windows-latest]
        modules:
          - rust: { toolchain: '1.92' }
          - node: { version: lts/* }
        steps:
          - modules: all
          - ndk: {}
          - name: build and install CLI
            run: cargo install tauri-cli --path ./crates/tauri-cli/ --locked --debug --target-dir target
          - name: build Tauri API
            working-directory: ./packages/api
            run: pnpm build
          - name: init Android Studio project
            working-directory: ./examples/api
            run: cargo tauri android init
          - name: build APK
            working-directory: ./examples/api
            run: cargo tauri android build

      test-api-e2e:
        extends: [rust, core, cli, js, e2e]
        strict_inputs: false # its pnpm scripts reach tauri's CLI script; see the e2e template
        image: ${{ matrix.os }}
        matrix:
          os: [ubuntu-latest, windows-latest, macos-latest]
        env:
          CARGO_INCREMENTAL: '0'
          HAS_CN_API_KEY: ${{ secrets.TAURI_E2E_CN_API_KEY != '' }}
          E2E_SPEC_RETRIES: '1'
        modules:
          - rust: { toolchain: '1.92' }
          - node: { version: lts/* }
          - apt:
              {
                packages:
                  [
                    libwebkit2gtk-4.1-dev,
                    webkitgtk-webdriver,
                    libgtk-3-dev,
                    libayatana-appindicator3-dev,
                    librsvg2-dev,
                    xvfb,
                    fluxbox,
                  ],
              }
        steps:
          - name: drop the desktop portal
            if: matrix.os == 'ubuntu-latest'
            run: sudo rm -f /usr/share/dbus-1/services/org.freedesktop.portal.Desktop.service
          - name: install msedgedriver (Windows)
            if: matrix.os == 'windows-latest'
            shell: pwsh
            trust_inputs: downloads the msedgedriver that matches the runner's WebView2, a tool outside the project
            run: |
              $ProgressPreference = 'SilentlyContinue'
              $client = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
              $version = @(
                "HKLM:\SOFTWARE\WOW6432Node\$client",
                "HKLM:\SOFTWARE\$client",
                "HKCU:\SOFTWARE\WOW6432Node\$client",
                "HKCU:\SOFTWARE\$client"
              ) | ForEach-Object { (Get-ItemProperty -Path $_ -ErrorAction SilentlyContinue).pv } | Where-Object { $_ } | Select-Object -First 1
              if (-not $version) { throw 'no WebView2 runtime found in the registry' }
              $dir = Join-Path $env:RUNNER_TEMP 'msedgedriver'
              New-Item -ItemType Directory -Force -Path $dir | Out-Null
              Invoke-WebRequest "https://msedgedriver.microsoft.com/$version/edgedriver_win64.zip" -OutFile "$dir\edgedriver.zip"
              Expand-Archive "$dir\edgedriver.zip" -DestinationPath $dir -Force
              Write-Host "WebView2 $version; $(& "$dir\msedgedriver.exe" --version)"
              $dir >> $env:GITHUB_PATH
          - modules: all
          - run: pnpm build:api
          - run: pnpm build:cli:debug
          - name: run e2e tests (Linux)
            if: matrix.os == 'ubuntu-latest'
            timeout-minutes: 45
            run: |
              xvfb-run --auto-servernum -- bash -c '
                fluxbox >/dev/null 2>&1 &
                sleep 1
                pnpm test:api-e2e
              '
          - name: run e2e tests (Windows)
            if: matrix.os == 'windows-latest'
            timeout-minutes: 45
            shell: pwsh
            trust_inputs: gsudo from winget runs the suite at medium integrity
            run: |
              winget install gerardog.gsudo --accept-source-agreements --accept-package-agreements
              icacls "$env:GITHUB_WORKSPACE" /grant "Everyone:(OI)(CI)F"
              sudo --integrity Medium pnpm test:api-e2e
          - name: run e2e tests (macOS)
            if: matrix.os == 'macos-latest' && env.HAS_CN_API_KEY == 'true'
            timeout-minutes: 45
            env:
              CN_API_KEY: ${{ secrets.TAURI_E2E_CN_API_KEY }}
            run: pnpm test:api-e2e
          - name: collect app crash reports (macOS)
            if: matrix.os == 'macos-latest' && failure()
            run: .scripts/ci/collect-macos-crash-reports.sh "$RUNNER_TEMP/crash-reports"
          - name: upload app crash reports (macOS)
            if: matrix.os == 'macos-latest' && failure()
            uses: actions/upload-artifact@v7
            with:
              name: macos-crash-reports
              path: ${{ runner.temp }}/crash-reports
              if-no-files-found: ignore

      test-api-e2e-android:
        extends: [rust, core, cli, js, e2e]
        strict_inputs: false # its pnpm scripts reach tauri's CLI script; see the e2e template
        env:
          CARGO_INCREMENTAL: '0'
          E2E_ANDROID_TARGET: x86_64
        modules:
          - rust: { toolchain: '1.92', targets: [x86_64-linux-android] }
          - node: { version: lts/* }
        steps:
          - modules: all
          - ndk: {}
          - name: enable KVM
            trust_inputs: lets the emulator use the runner's KVM device
            run: |
              echo 'KERNEL=="kvm", GROUP="kvm", MODE="0666", OPTIONS+="static_node=kvm"' | sudo tee /etc/udev/rules.d/99-kvm4all.rules
              sudo udevadm control --reload-rules
              sudo udevadm trigger --name-match=kvm
          - run: pnpm build:api
          - run: pnpm build:cli:debug
          - name: build the APK
            working-directory: ./examples/api
            run: |
              pnpm tauri android init --ci --skip-targets-install
              pnpm tauri android build --debug --apk --target $E2E_ANDROID_TARGET
          - name: run e2e tests
            uses: reactivecircus/android-emulator-runner@v2
            timeout-minutes: 60
            with:
              api-level: 35
              arch: x86_64
              target: google_apis
              profile: pixel_6
              emulator-options: -no-window -gpu swiftshader_indirect -noaudio -no-boot-anim -camera-back none
              disable-animations: true
              script: E2E_SKIP_BUILD=1 E2E_SPEC_RETRIES=1 pnpm test:api-e2e:android
          - name: upload appium logs
            if: failure()
            uses: actions/upload-artifact@v7
            with:
              {
                name: android-appium-logs,
                path: packages/api-e2e/logs,
                if-no-files-found: ignore,
              }

      test-api-e2e-ios:
        extends: [rust, core, cli, js, e2e]
        strict_inputs: false # its pnpm scripts reach tauri's CLI script; see the e2e template
        image: macos-latest
        env:
          CARGO_INCREMENTAL: '0'
        modules:
          - rust: { toolchain: '1.92', targets: [aarch64-apple-ios-sim] }
          - node: { version: lts/* }
        steps:
          - modules: all
          - name: boot the iOS simulator
            run: |
              udid=$(xcrun simctl list devices available --json | jq -r '
                .devices
                | to_entries
                | map(select(.key | contains(".iOS-")))
                | sort_by(.key | capture("iOS-(?<major>[0-9]+)-(?<minor>[0-9]+)") | [(.major | tonumber), (.minor | tonumber)])
                | reverse
                | map(.value[] | select(.isAvailable and ((.deviceTypeIdentifier // .name) | contains("iPhone"))))
                | .[0].udid
              ')
              echo "booting $udid"
              xcrun simctl boot "$udid"
              echo "E2E_IOS_DEVICE=$udid" >> "$GITHUB_ENV"
          - name: download WebDriverAgent
            working-directory: ./packages/api-e2e
            env:
              APPIUM_HOME: ${{ github.workspace }}/packages/api-e2e
            run: |
              pnpm exec appium driver run xcuitest download-wda -- --outdir "$RUNNER_TEMP/wda" --platform iOS --kind sim
              echo "E2E_IOS_WDA=$RUNNER_TEMP/wda/WebDriverAgentRunner-Runner.app" >> "$GITHUB_ENV"
          - run: pnpm build:api
          - run: pnpm build:cli:debug
          - name: build the simulator app
            working-directory: ./examples/api
            run: |
              pnpm tauri ios init --ci --skip-targets-install
              pnpm tauri ios build --debug --target aarch64-sim --no-sign
          - name: wait for the simulator
            run: xcrun simctl bootstatus "$E2E_IOS_DEVICE" -b
          - name: run e2e tests
            timeout-minutes: 60
            env: { E2E_SKIP_BUILD: '1', E2E_SPEC_RETRIES: '1' }
            run: pnpm test:api-e2e:ios
          - name: upload appium logs
            if: failure()
            uses: actions/upload-artifact@v7
            with:
              {
                name: ios-appium-logs,
                path: packages/api-e2e/logs,
                if-no-files-found: ignore,
              }
          - name: collect app crash reports
            if: failure()
            run: .scripts/ci/collect-macos-crash-reports.sh "$RUNNER_TEMP/crash-reports"
          - name: upload app crash reports
            if: failure()
            uses: actions/upload-artifact@v7
            with:
              {
                name: ios-crash-reports,
                path: '${{ runner.temp }}/crash-reports',
                if-no-files-found: ignore,
              }

      xcode-script:
        extends: [rust, cli, js]
        inputs: [/packages/cli, /.scripts/ci/xcode-script-resolution.mjs]
        image: macos-latest
        modules:
          - rust: { toolchain: '1.92' }
          - node: { version: lts/*, install: false }
          - deno: { version: v2.x }
        steps:
          - modules: all
          - name: build the CLI
            trust_inputs: tauri's pnpm scripts can reach packages/cli/tauri.js, tauri's own CLI, which writes nothing to $GITHUB_ENV or $GITHUB_PATH
            run: |
              pnpm i --frozen-lockfile --filter @tauri-apps/cli
              pnpm build:cli:debug
              cargo build -p tauri-cli --bin cargo-tauri
          - name: test
            timeout-minutes: 20
            run: node .scripts/ci/xcode-script-resolution.mjs

      rustfmt:
        triggers: { pull_requests: true, manual: true } # as in tauri: pull requests only
        inputs: ['*.rs', rustfmt.toml]
        modules:
          - rust: { components: [rustfmt], cache: false }
        steps:
          - modules: all
          - run: cargo fmt --all -- --check

      prettier:
        triggers: { pull_requests: true, manual: true } # as in tauri: pull requests only
        extends: js
        inputs: ['**'] # prettier checks every file .prettierignore leaves in
        modules:
          - node: { version: lts/* }
        steps:
          - modules: all
          - run: pnpm format:check

      taplo:
        triggers: { pull_requests: true, manual: true } # as in tauri: pull requests only
        github: { name: taplo (.toml files) }
        inputs: ['*.toml']
        modules:
          - rust: { cache: false, tools: [taplo-cli] }
        steps:
          - modules: all
          - run: taplo fmt --check --diff

      eslint:
        triggers: { pull_requests: true, manual: true } # as in tauri: pull requests only
        extends: js
        inputs: [/packages]
        modules:
          - node: { version: lts/* }
        steps:
          - modules: all
          - run: pnpm eslint:check

      typescript:
        triggers: { pull_requests: true, manual: true } # as in tauri: pull requests only
        extends: js
        inputs: [/packages]
        modules:
          - node: { version: lts/* }
        steps:
          - modules: all
          - run: pnpm build
            working-directory: packages/api
            trust_inputs: tauri's pnpm scripts can reach packages/cli/tauri.js, tauri's own CLI, which writes nothing to $GITHUB_ENV or $GITHUB_PATH
          - run: pnpm ts:check

      # Regenerates the API bundle and fails on a diff.
      check-api:
        triggers: { pull_requests: true, manual: true } # as in tauri: pull requests only
        extends: js
        inputs: [/packages/api, /crates/tauri/scripts]
        modules:
          - node: { version: lts/* }
        steps:
          - modules: all
          - name: build api
            run: pnpm build
            working-directory: packages/api
            trust_inputs: tauri's pnpm scripts can reach packages/cli/tauri.js, tauri's own CLI, which writes nothing to $GITHUB_ENV or $GITHUB_PATH
          - name: check api
            run: ./.scripts/ci/has-diff.sh

      # Regenerates the config and ACL schemas and fails on a diff: the generator's build script reads tauri-utils and
      # the CLI's version metadata, and writes the schemas and the CLI's copy of the config schema.
      check-schema:
        triggers: { pull_requests: true, manual: true } # as in tauri: pull requests only
        inputs:
          - Cargo.toml
          - /Cargo.lock
          - /.cargo
          - /crates/tauri-schema-generator
          - /crates/tauri-utils
          - /crates/tauri-cli/metadata-v2.json
          - /crates/tauri-cli/config.schema.json
        modules:
          - rust: {}
          - apt: { packages: [libgtk-3-dev] }
        steps:
          - modules: all
          - name: generate schemas
            run: cargo build --manifest-path ./crates/tauri-schema-generator/Cargo.toml
          - name: check schemas
            run: ./.scripts/ci/has-diff.sh
      audit-rust: { extends: audit-rust, steps: [modules: all, audit-rust: {}] }
      audit-js: { extends: audit-js, steps: [modules: all, audit-js: {}] }
      cargo-vet:
        extends: cargo-vet
        triggers: { pushes: [dev], manual: true }
        steps: [modules: all, cargo-vet: {}]

  # The advisory databases and toolchains move without a commit, so these run every time.
  scheduled:
    strict_inputs: false # a scheduled run runs every job, so nothing here skips
    triggers:
      schedules:
        - { name: daily, cron: '0 0 * * *' }
        - { name: weekly, cron: '0 6 * * 1' }
      manual: true
    github:
      permissions: { contents: read }
    jobs:
      audit-rust-daily:
        {
          extends: audit-rust,
          triggers: { schedules: [daily], manual: true },
          steps: [modules: all, audit-rust: {}],
        }
      audit-js-daily:
        {
          extends: audit-js,
          triggers: { schedules: [daily], manual: true },
          steps: [modules: all, audit-js: {}],
        }
      cargo-vet-daily:
        {
          extends: cargo-vet,
          triggers: { schedules: [daily], manual: true },
          steps: [modules: all, cargo-vet: {}],
        }
      xcode-script-latest:
        extends: [rust, cli, js]
        inputs: [/packages/cli, /.scripts/ci/xcode-script-resolution.mjs]
        triggers: { schedules: [weekly], manual: true }
        image: macos-latest
        modules:
          - rust: { toolchain: '1.92' }
          - node: { version: lts/*, install: false }
          - deno: { version: v2.x }
        steps:
          - modules: all
          - name: build the CLI
            run: |
              pnpm i --frozen-lockfile --filter @tauri-apps/cli
              pnpm build:cli:debug
              cargo build -p tauri-cli --bin cargo-tauri
          - name: test against the latest Xcode project format
            timeout-minutes: 20
            run: node .scripts/ci/xcode-script-resolution.mjs --latest
```

The modules read Tauri's root manifests. Shortened, they are:

```toml title="Cargo.toml"
[workspace]
members = ["crates/*", "packages/cli", "examples/api/src-tauri"]
resolver = "3"
```

```json title="package.json"
{
  "name": "tauri-workspace",
  "private": true,
  "packageManager": "pnpm@12.18.0"
}
```

```yaml title="pnpm-workspace.yaml"
packages:
  - packages/api
  - packages/api-e2e
  - packages/cli
  - examples/api
```

```yaml title="pnpm-lock.yaml"
lockfileVersion: '9.0'
```

and the two generated-file checks end with Tauri's script:

```sh title=".scripts/ci/has-diff.sh"
#!/bin/bash

# Copyright 2019-2024 Tauri Programme within The Commons Conservancy
# SPDX-License-Identifier: Apache-2.0
# SPDX-License-Identifier: MIT

git_output=$(git diff --ignore-submodules --name-only HEAD)
if [ -z "$git_output" ];
then
  echo "✔ working directory is clean"
else
  echo "✘ found diff:"
  echo "$git_output"
  exit 1
fi
```

Some steps set `trust_inputs`, and four end-to-end jobs set `strict_inputs: false`. Tauri's pnpm scripts can reach
`packages/cli/tauri.js`, which starts Tauri's own CLI, and cigen can't follow a script into a program it doesn't read.
The end-to-end jobs run that CLI, and their inputs hold its sources. The API package's build never starts it. Nothing
in Tauri writes `$GITHUB_ENV` or `$GITHUB_PATH`. The other trusted steps install tools from outside the project: `cross` at a pinned commit,
msedgedriver and gsudo on Windows, and the runner's NDK and KVM device.

## What runs where

The figures are job runs over the 100 commits. A job with several matrix entries counts each entry once a commit, and
the table gives the mean per entry.

| Job                    | Entries | Tauri, push to `dev` | Tauri, pull request | cigen | cigen, tags fixed |
| ---------------------- | ------: | -------------------: | ------------------: | ----: | ----------------: |
| `test-core`            |      10 |                  100 |                  57 |    78 |                72 |
| `clippy`               |       5 |                  100 |                  81 |    95 |                94 |
| `test-cli-rs`          |       4 |                  100 |                  58 |    72 |                72 |
| `test-bundler`         |       3 |                  100 |                  42 |    58 |                58 |
| `test-cli-js`          |       3 |                  100 |                   5 |    75 |                75 |
| `test-api-e2e`         |       3 |                  100 |                  23 |   100 |                95 |
| `test-api-e2e-android` |       1 |                  100 |                  25 |   100 |                95 |
| `test-api-e2e-ios`     |       1 |                  100 |                  25 |   100 |               100 |
| `xcode-script`         |       1 |                    6 |                   6 |    75 |                75 |
| `audit-rust`           |       1 |                   39 |                  39 |    41 |                41 |
| `audit-js`             |       1 |                   39 |                  39 |    45 |                45 |
| `test-android`         |       3 |                      |                   6 |   100 |                95 |
| `check-api`            |       1 |                      |                  24 |    45 |                45 |
| `check-schema`         |       1 |                      |                  10 |    48 |                48 |
| `eslint`               |       1 |                      |                  21 |    45 |                45 |
| `typescript`           |       1 |                      |                  21 |    45 |                45 |
| `rustfmt`              |       1 |                      |                 100 |    89 |                89 |
| `taplo`                |       1 |                      |                 100 |    41 |                41 |
| `prettier`             |       1 |                      |                 100 |   100 |               100 |

The two cigen columns differ in how they treat actions named by tag. Tauri's jobs name `actions/setup-java@v5`,
`reactivecircus/android-emulator-runner@v2` and `taiki-e/install-action@v2`, and the port names them the same way.
The `deno` module pins `denoland/setup-deno` to a commit, so the Xcode script's jobs name no tag. In CI, cigen hashes the commit a tag points to when the job runs. A replay can't know where a
tag pointed at a past commit, so by default it runs every job that names one. The second column treats the tags as
fixed, which is closer to what CI would do. `cargo-vet` isn't in the table: it ran on 41 commits in the port, and on 25
in Tauri's.

On pushes to `dev`, the jobs in the first eleven rows and `cargo-vet` are 3,400 job runs. Tauri ran 3,109 of them. cigen would have run
2,641, or 2,559 with the tags fixed. The Rust tests skip when a commit changes no crate they build. Each of `test-core`'s native entries
skipped 28 of the 100, and `test-bundler` skipped 42. `clippy` checks every crate, so it ran on 95.

On pull requests, cigen runs most jobs more often than Tauri's filters, for two reasons:

- **The filters miss inputs.** The extra runs of `test-cli-js` and `test-android` are the misses above.
- **cigen's inputs are wider.** `test-api-e2e` and `xcode-script` build Tauri's CLI, so they read every crate the CLI
  builds on, where their filters name a few folders. `check-schema` builds the generator, which compiles all of
  `tauri-utils`. The stable Rust toolchain moved once in the 100 commits, on 27 November, and every job on `stable`
  ran then.

The format checks run on every pull request in Tauri. In the port, `rustfmt` skips a commit that changes no Rust file,
and `taplo` one that changes no TOML file.

## Limits

- **The figures come from a replay.** `cigen replay` decides each job's run or skip from git history, assuming every
  run passed, on the first-parent history of `dev`. Each commit counts as a push of its own. The pull request columns
  apply each workflow's `paths:` filter to the files each commit changed. Pull requests with several pushes aren't
  modelled on either side.
- **The replay used cigen 0.13.41.** It has three fixes this port found: a `link:` to another package's build folder
  (#1089), a default branch other than `main` (#1087) and `--manifest-path` (#1088). Before them, the 11 jobs with the
  `node` module ran on every commit, and over all 44 entries (pushes and pull request jobs alike) cigen skipped 16.5% of
  job runs. With them it skips 23.2%. The `apt` (0.13.40) and `deno` (0.13.41) modules raise that to 23.8%. The `apt` module
  changed no decision, since no commit changed a job's packages. The `deno` module names `denoland/setup-deno` by
  commit, so `xcode-script` ran on 75 commits in place of 100.
- **There are no minutes.** We didn't measure Tauri's job times, so the figures are job runs. The end-to-end and
  Android jobs take longest, and they're the ones the port runs most.
- **The port ran in a fork on GitHub Actions with cigen 0.13.36.** GitHub accepted the generated workflow and its 46
  jobs. On the first push, the planner and 22 Linux, Windows and Android jobs passed. They included the Android
  emulator's end-to-end job. A second push with no changes skipped all 22. Two things were still red on every push, so
  `cigen_gate` failed each time:
  - `audit-rust` runs Tauri's own `cargo audit` command, which fails on a new advisory for `zbus`,
    [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724). Tauri's own scheduled audit on `dev` failed
    on it [the same day](https://github.com/tauri-apps/tauri/actions/runs/52195157595).
  - Hosted macOS runners weren't available to the fork. Over three pushes in five hours, most macOS jobs waited about
    35 minutes for a runner and were cancelled. Two got one on the second push and passed.
- **In the fork runs, a macOS job needed a runner just to skip.** `macos-latest` names no architecture, so on 0.13.36
  each macOS job checked its own pass inside the job. On the third push, the two macOS jobs that had passed were
  cancelled while they waited for a runner to skip on. Since 0.13.39 the port maps `macos-latest` to `macos-arm64` with
  `github: { runner_labels }` (#1107). The planner now decides all 13 macOS jobs, so a skip takes no runner. The
  mapping holds while GitHub's `macos-latest` runs on Arm64.
- **The config differs from Tauri's workflows** in a few places:
  - `test-core` and `clippy` install their Linux packages on the Android entries too. Tauri installs them only for the
    x86_64 Linux entry. The `apt` module runs on every Linux runner and takes no matrix condition. The Android entries
    build with `cross` in a container of its own, so the packages change nothing there, and the module's `.deb` cache
    makes them quick.
  - `bench.yml` isn't ported. It pushes results to another repository on every push to `dev`.
  - The release, publish, covector and Docker workflows aren't ported, and neither are the license header and change
    file checks.
  - The iOS end-to-end job runs on every commit. Its simulator step finds a device and writes
    the device ID to `$GITHUB_ENV` (`echo "E2E_IOS_DEVICE=$udid" >> "$GITHUB_ENV"`). cigen can't read a value the step
    computes at run time, so it can't tell what the later steps run with. The job sets `strict_inputs: false`, so cigen
    sets the step aside and counts it as reading the whole project. The job therefore hashes every file. The step's
    `jq` program was refused too until 0.13.37 (#1095), and its `xcrun simctl` commands until 0.13.38 (#1109).

## Try it on your repository

[`cigen replay`](/docs/replay/) runs the same estimate on your own history, with no CI, and
[`cigen explain`](/docs/cli/) shows what each job's key covers. The [converting guide](/docs/converting/) takes an
existing workflow to a cigen config.

## Method

- **Tauri's config:** read at
  [3da58562f](https://github.com/tauri-apps/tauri/tree/3da58562fd5bf671610d2d71d169665b44710498) (23 December 2026).
  The 14 ported workflows are `audit`, `check-generated-files`, `fmt`, `lint-js`, `lint-rust`, `supply-chain`,
  `test-android`, `test-api-e2e`, `test-api-e2e-mobile`, `test-bundler`, `test-cli-js`, `test-cli-rs`,
  `test-cli-xcode-script` and `test-core`.
- **The replay:** the 100 first-parent commits on `dev` after
  [3376e61fa](https://github.com/tauri-apps/tauri/commit/3376e61fa85ca9b37e78cbf5c9610ac3be1920b3), up to 3da58562f
  (25 November to 23 December 2026): 4,400 job runs, 3,400 of them in the jobs that run on pushes to `dev`.
- **Correctness:** we listed every commit where cigen skipped a job that Tauri's filter would have run. There were 71
  such skips, all in three jobs. `rustfmt` skipped 11 commits that changed no Rust file, `taplo` 59 that changed no TOML file, and
  `audit-js` one that changed only a `Cargo.toml`.
