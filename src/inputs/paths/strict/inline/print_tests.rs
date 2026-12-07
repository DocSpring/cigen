//! Tests for the one-line print reading.

use super::{Inline, node, python, ruby};

#[test]
fn a_print_of_literals_and_names_only_prints() {
    for code in [
        "print(1)",
        "print('a', \"b\", x)",
        "print(r'\\d', b'x', sep='')",
        "print('a' + 'b');",
        "print()",
    ] {
        assert_eq!(python(&["-c", code]), Inline::Filter, "{code}");
    }
    assert_eq!(python(&["-I", "-c", "print(1)"]), Inline::Filter);
    for code in [
        "print RUBY_ENGINE, '-', RUBY_VERSION",
        "puts(\"a\" + RUBY_VERSION)",
        "p 1",
        "puts \"a#b\"",
    ] {
        assert_eq!(ruby(&["-e", code]), Inline::Filter, "{code}");
    }
    assert_eq!(node(&["-p", "'v' + 1"]), Inline::Filter);
    assert_eq!(node(&["-e", "console.log('a', 1);"]), Inline::Filter);
}

#[test]
fn anything_more_may_run_a_program() {
    for code in [
        "print(open('x').read())",
        "print(__import__('os').system('x'))",
        "print(eval('1'))",
        "import os; print(1)",
        "print(f'{x}')",
        "print(F\"{os.system('x')}\")",
        "print('''a''')",
        "print(x[0])",
        "print(sys.version)",
        "print(1) or exit()",
        "print(x:=1)",
        "print(lambda: 1)",
        "pass",
    ] {
        assert_eq!(python(&["-c", code]), Inline::Runs, "{code}");
    }
    assert_eq!(python(&["-m", "x", "-c", "print(1)"]), Inline::Runs);
    assert_eq!(
        python(&["--check-hash-based-pycs", "always", "-c", "print(1)"]),
        Inline::Runs
    );
    for code in [
        "puts `x`",
        "puts \"#{`x`}\"",
        "puts \"#$x\"",
        "puts exit",
        "puts system('x')",
        "print File.read('x')",
        "puts %x(x)",
    ] {
        assert_eq!(ruby(&["-e", code]), Inline::Runs, "{code}");
    }
    assert_eq!(ruby(&["-rx", "-e", "p 1"]), Inline::Runs);
    assert_eq!(ruby(&["-i", "-e", "p 1"]), Inline::Runs);
    for (option, code) in [
        ("-p", "require('./package.json').version"),
        ("-p", "`${x}`"),
        ("-p", "process.exit()"),
        ("-e", "console.log(require('x'))"),
        ("-e", "console.log(1); f()"),
        ("-e", "console.error(1)"),
    ] {
        assert_eq!(node(&[option, code]), Inline::Runs, "{option} {code}");
    }
    assert_eq!(node(&["-r", "./x.js", "-p", "1"]), Inline::Runs);
}
