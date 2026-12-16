//! pytest's `-m` and `-k` take an expression, never a path, so a plain variable in double quotes
//! there names no script (#870). Every other spelling still refuses the step.

use super::{moves, refused};

#[test]
fn a_quoted_variable_in_pytests_m_or_k_is_read() {
    for text in [
        "pytest -n auto -m \"not release and not docs$PYTEST_SLOW\"",
        "pytest -m \"not slow${EXTRA}\"",
        "pytest -m\"not slow$EXTRA\"",
        "pytest -k \"$SELECTION\"",
        "pytest -k\"test_$NAME\"",
        "pytest -x -m \"$MARKERS\" tests/unit",
        "pytest --maxfail=1 -m \"$MARKERS\"",
        "pytest tests/unit -m \"$MARKERS\"",
        "py.test -m \"$MARKERS\"",
        "python -m pytest -m \"$MARKERS\"",
        "python3.12 -m pytest -k \"$NAME\"",
        "uv run pytest -m \"not slow$EXTRA\"",
    ] {
        assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
    }
}

#[test]
fn every_other_spelling_is_refused() {
    for text in [
        // Unquoted, the value splits into arguments: `-p plugin` or a path.
        "pytest -m $MARKERS",
        "pytest -m not_slow$EXTRA",
        // A command's output, or an operator, is more than a variable.
        "pytest -m \"$(cat markers)\"",
        "pytest -m \"${X:-slow}\"",
        // In a cluster, or after an option that takes a value, `-m` may not be pytest's `-m`.
        "pytest -vm \"$MARKERS\"",
        "pytest -p -m \"$MARKERS\"",
        "pytest --rootdir -m \"$MARKERS\"",
        // After `--`, every word is a path.
        "pytest -- -m \"$MARKERS\"",
        // Options whose value names a file or a plugin.
        "pytest -p \"$PLUGIN\"",
        "pytest --rootdir \"$ROOT\"",
        "pytest -c \"$CONFIG\"",
        // A positional argument is a path.
        "pytest \"$DIR\"",
        "pytest -m slow \"$DIR\"",
        // Only pytest's own `-m`.
        "python -m \"$MODULE\"",
        "python -m pytest_other -m \"$MARKERS\"",
        "uv run --with x pytest -m \"$MARKERS\"",
        "ruff -m \"$X\"",
        // A `${{ … }}` cigen can't read: GitHub writes its text in before bash runs.
        "pytest -m \"${CIGEN_TEMPLATE}\"",
        // A matrix value cigen doesn't know is left as the expression, refused.
        "pytest -m \"${{ matrix.markers }}\"",
    ] {
        let why = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
        assert!(!why.is_empty(), "{text}");
    }
}
