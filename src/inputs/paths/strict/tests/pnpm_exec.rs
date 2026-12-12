//! Options after the program of `pnpm exec` or `pnpm dlx` are the program's: pnpm doesn't read
//! them (Immich's `pnpm exec playwright install chromium --only-shell`).

use super::refused;

#[test]
fn options_after_the_program_are_the_programs() {
    for text in [
        "pnpm exec playwright install chromium --only-shell",
        "pnpm --silent exec playwright install --with-deps --only-shell",
        "pnpm dlx prettier --check --node-options x .",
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
        // Other commands and other managers read every word.
        "pnpm run build --shell-emulator",
        "npm exec playwright install --node-options x",
        "yarn exec playwright --shell-mode",
    ] {
        assert!(refused(text).is_some(), "{text}: {:?}", refused(text));
    }
}
