use super::on_push;

#[test]
fn what_holds_on_a_push() {
    let main = Some("main");
    for (expression, expected) in [
        // From real workflows.
        ("github.event_name != 'pull_request'", Some(true)),
        (
            "${{ github.event_name == 'push' || (github.event_name == 'pull_request' && github.event.pull_request.head.repo.full_name == github.repository) }}",
            Some(true),
        ),
        ("!github.event.pull_request.head.repo.fork", Some(true)),
        ("!github.event.created", Some(true)),
        ("github.actor != 'dependabot[bot]'", None),
        ("needs.build-arch.outputs.should-push == 'true'", None),
        // The branch.
        ("github.ref == 'refs/heads/main'", Some(true)),
        ("github.ref == 'refs/heads/release'", Some(false)),
        ("startsWith(github.ref, 'refs/tags/')", Some(false)),
        ("github.ref_name == 'MAIN'", Some(true)),
        ("github.event_name == 'pull_request'", Some(false)),
        (
            "github.event_name == 'schedule' || github.event_name == 'workflow_dispatch'",
            Some(false),
        ),
        ("contains(github.event.head_commit.message, '[skip]')", None),
        // Text around a `${{ }}` makes the whole `if:` a string, true when it isn't empty.
        ("${{ github.event_name }} == 'pull_request'", Some(true)),
        ("${{ false }} || ${{ false }}", Some(true)),
        ("${{ false }}${{ false }}", None),
        // Status functions, on a push whose jobs pass.
        ("success()", Some(true)),
        ("always()", Some(true)),
        ("failure()", Some(false)),
        ("!cancelled() && github.event_name == 'push'", Some(true)),
        // What can't be told stays so, unless the rest decides.
        (
            "github.actor == 'x' || github.event_name == 'push'",
            Some(true),
        ),
        (
            "github.actor == 'x' && github.event_name == 'pull_request'",
            Some(false),
        ),
        ("github.actor == 'x' && github.event_name == 'push'", None),
        ("vars.DEPLOY == 'true'", None),
        ("true", Some(true)),
        ("github.event_name ==", None),
    ] {
        assert_eq!(on_push(expression, main), expected, "{expression}");
    }
    assert_eq!(on_push("github.ref == 'refs/heads/main'", None), None);
}

/// A `}}` inside a string literal doesn't end an expression: this `if:` is one expression,
/// evaluated as one, not a string with text around an expression (which always holds).
#[test]
fn a_closing_brace_pair_in_a_literal_is_part_of_the_expression() {
    assert_eq!(
        on_push("${{ startsWith('}}', 'x') }}", Some("main")),
        Some(false)
    );
}
