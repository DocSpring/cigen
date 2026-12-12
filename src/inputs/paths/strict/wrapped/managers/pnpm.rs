//! pnpm's `exec` and `dlx`, which hand every word after their program to it.

/// Node's package managers and their runners, whose options can run a program too.
const MANAGERS: &[&str] = &[
    "npm", "npx", "pnpm", "pnpx", "yarn", "yarnpkg", "bun", "bunx", "corepack",
];

/// The words pnpm itself reads. Everything after the program of `pnpm exec` or `pnpm dlx` is
/// that program's (`pnpm exec playwright install --only-shell`): pnpm stops parsing there
/// (`trailing_var_arg` on its `exec` arguments, `escapeArgs` in the JavaScript CLI before it).
/// Only when nothing but options comes before `exec`, so it can't be an option's value, and
/// when the program isn't a package manager itself, whose own options are read as pnpm's are
/// (`pnpm exec npm --userconfig .npmrc.ci`).
pub(super) fn own<'a>(program: &str, texts: &'a [&'a str]) -> &'a [&'a str] {
    let at = texts.iter().position(|text| !text.starts_with('-'));
    match at {
        Some(at)
            if program == "pnpm"
                && matches!(texts[at], "exec" | "dlx")
                && texts.get(at + 1).is_some_and(|next| {
                    let name = next.rsplit('/').next().unwrap_or(next);
                    !next.starts_with('-') && !MANAGERS.contains(&name)
                }) =>
        {
            &texts[..=at]
        }
        _ => texts,
    }
}
