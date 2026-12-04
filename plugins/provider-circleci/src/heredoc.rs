//! Reading a pipeline value into a shell variable exactly as CircleCI filled it in. CircleCI
//! can't escape a value for a shell or JSON, and sets an empty value under `environment:` to
//! `<nil>`, so the value is read from a quoted heredoc (`\<<`, CircleCI's escape for a literal
//! `<<`), which keeps quotes, backslashes and `$` as they are.

/// Ends each heredoc. A value holding this line would end the heredoc early, and the rest of the
/// value would run as shell, so the line ends with the pipeline's id, made when the pipeline is
/// triggered: whoever sets a value can't know it.
pub(crate) const VALUE_END: &str = "CIGEN_PARAMETER_VALUE_END_<< pipeline.id >>";

/// Shell lines that set `$variable` to the value of the pipeline value `name`
/// (`pipeline.parameters.suite`). The `printf .` keeps the value's trailing newlines, which
/// `$(...)` would drop; then the dot and the heredoc's own last newline come off.
pub(crate) fn read_value(variable: &str, name: &str) -> String {
    format!(
        "{variable}=$(cat \\<<'{VALUE_END}'\n<< {name} >>\n{VALUE_END}\nprintf .)\n{variable}=${{{variable}%.}}\n{variable}=${{{variable}%?}}\n"
    )
}
