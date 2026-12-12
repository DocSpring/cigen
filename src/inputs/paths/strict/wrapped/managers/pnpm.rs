//! pnpm's `exec` and `dlx`, which hand every word after their program to it.

/// The words pnpm itself reads. Everything after the program of `pnpm exec` or `pnpm dlx` is
/// that program's (`pnpm exec playwright install --only-shell`): pnpm stops parsing there
/// (`trailing_var_arg` on its `exec` arguments, `escapeArgs` in the JavaScript CLI before it).
/// Only when nothing but options comes before `exec`, so it can't be an option's value.
pub(super) fn own<'a>(program: &str, texts: &'a [&'a str]) -> &'a [&'a str] {
    let at = texts.iter().position(|text| !text.starts_with('-'));
    match at {
        Some(at)
            if program == "pnpm"
                && matches!(texts[at], "exec" | "dlx")
                && texts.get(at + 1).is_some_and(|next| !next.starts_with('-')) =>
        {
            &texts[..=at]
        }
        _ => texts,
    }
}
