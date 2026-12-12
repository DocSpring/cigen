//! Options after the program of `pnpm exec` or `pnpm dlx` are the program's: pnpm doesn't read
//! them (Immich's `pnpm exec playwright install chromium --only-shell`). `pnpm dlx` fetches a
//! package, so each here has an exact version (#715).

use super::refused;

#[test]
fn options_after_the_program_are_the_programs() {
    for text in [
        "pnpm exec playwright install chromium --only-shell",
        "pnpm --silent exec playwright install --with-deps --only-shell",
        "pnpm dlx prettier@3.0.0 --check --node-options x .",
    ] {
        assert_eq!(refused(text), None, "{text}");
    }
}

#[test]
fn pnpm_still_reads_its_own_options() {
    for text in [
        // Before the program, or before `exec`.
        "pnpm exec --shell-mode playwright install",
        "pnpm exec --filter web --shell-mode playwright install",
        "pnpm --shell-emulator exec playwright install",
        // `exec` may be an option's value, so every word counts.
        "pnpm --filter web exec playwright --shell-mode",
        // A package manager after `exec` reads its own options (#714 review).
        "pnpm exec npm --userconfig .npmrc.ci run test",
        "pnpm exec npm config set node-options x",
        "pnpm exec yarn --shell-emulator",
        "pnpm dlx ./node_modules/.bin/npm --node-options x",
        // At a version, or through another wrapper (#714 review, round 2).
        "pnpm dlx npm@10.0.0 --userconfig .npmrc.ci run test",
        "pnpm dlx npm@10.0.0 config set node-options x",
        "pnpm dlx yarn@1.0.0 --shell-emulator",
        "pnpm exec env npm --userconfig .npmrc.ci run test",
        "pnpm exec env FOO=1 npm --userconfig .npmrc.ci run test",
        "pnpm exec corepack npm --userconfig .npmrc.ci run test",
        // Other commands and other managers read every word.
        "pnpm run build --shell-emulator",
        "npm exec playwright install --node-options x",
        "yarn exec playwright --shell-mode",
    ] {
        assert!(refused(text).is_some(), "{text}: {:?}", refused(text));
    }
}
