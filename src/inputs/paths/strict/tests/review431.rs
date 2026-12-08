//! #431: what each form the grammar now reads still refuses once it becomes unsafe.

use super::{moves, refused};

fn refuses(texts: &[&str]) {
    for text in texts {
        assert!(
            refused(text).is_some(),
            "{text} was read: {:?}",
            moves(text)
        );
    }
}

fn reads(texts: &[&str]) {
    for text in texts {
        assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
    }
}

#[test]
fn a_substitution_is_read_as_the_steps_own_commands() {
    reads(&[
        "name=$(basename \"$(dirname \"$dir\")\")",
        "MODEL_DIR=\"$(echo \"${dirs}\" | tr '\\n' ',')\" bin/rake annotate:clean",
        "basename \"$D\"",
        "dirname \"$D\"",
    ]);
    refuses(&[
        "X=$(sh $S)",
        "echo \"$(bash \"$F\")\"",
        "name=$(basename \"$(sh $S)\")",
        "X=$(cat ./$D/f)",
        "X=$(python3 -c 'import os')",
        "X=$(echo $S | sh)",
        "X=$(cd $D && make)",
        "X=$(eval $C)",
        // A word `time` skips as an option is read too.
        "time -$(sh $S)",
        "time -p -$(bash $S)",
        "dirname \"$D\" | sh",
        "basename \"$(make)\" > out\nmake",
        // #488's review: what a bare redirection reads is the substitution's output.
        "X=$(< \"$F\")",
        "X=$(< $(echo f))",
        "FEATURES=\"$(<$F)\" cargo test",
        "for f in tools/*.sh; do X=$(<$f); done",
        "sh -c \"$(<$F)\"",
    ]);
    reads(&["X=$(< tools/list)"]);
}

#[test]
fn an_inline_filter_keeps_its_own_text_and_may_follow_a_pipe() {
    reads(&[
        "awk 'NR == 1 { print $1 }' f",
        "getent ahostsv4 storage | awk 'NR == 1 { print $1 }'",
        "echo x | sed -n 's/a*/b/p'",
        "ruby -e 'p RUBY_VERSION'",
        // With `-e`, ruby runs that text, never what it reads.
        "echo x | ruby -e 'puts 1'",
    ]);
    refuses(&[
        "awk '{system($1)}' f",
        "awk '{print $1 | \"sh\"}' f",
        "echo x | awk '{\"sh\" | getline y}'",
        "awk -f $S f",
        "awk '{print}' -f tools/x.awk",
        "echo x | awk '{print}' --exec tools/x.awk",
        "awk \"$P\" f",
        "awk '{print}' $F | sh",
        "echo x | awk '{print}' $F",
        "echo x | sed 's/x/y/e'",
        "echo x | sed -f $S",
        "echo x | perl -ne 'print'",
    ]);
}

#[test]
fn a_subshell_after_bang_reads_only_when_it_never_moves() {
    reads(&[
        "if ! (SKIP_DB=1 bin/rails runner \"puts 'booted'\"); then echo no; exit 1; fi",
        "! (make; make test)",
    ]);
    refuses(&[
        "! (cd a; make)",
        "! (pushd a; make)",
        "! (cd \"$D\")",
        "! (make && cd b)",
        "if ! (cd tools && make); then exit 1; fi",
        "echo x | (sh)",
        "make | (cd a; make)",
        "! (eval $X)",
    ]);
}

#[test]
fn ruby_prints_a_constant_or_its_predicate_and_nothing_else() {
    reads(&[
        "ruby --disable=gems -v -e 'puts \"YJIT: #{RubyVM::YJIT.enabled?}\"'",
        "ruby -e 'puts \"#{RUBY_VERSION}\"'",
        "ruby --disable-gems -e 'puts 1'",
    ]);
    refuses(&[
        "ruby -e 'puts \"#{system(\"x\")}\"'",
        "ruby -e 'puts \"#{x}\"'",
        "ruby -e 'puts \"#{`x`}\"'",
        "ruby -e 'puts \"#{Kernel.exec}\"'",
        "ruby -e 'puts \"#{A.b(1)}\"'",
        "ruby -e 'puts \"#{A.b?(1)}\"'",
        "ruby -e 'puts \"#{a.b?}\"'",
        "ruby -e 'puts \"#{A.b?.c?}\"'",
        "ruby -e 'puts \"#{A::b}\"'",
        "ruby -e 'puts \"#{A}#{\"#{x}\"}\"'",
        "ruby --disable=gems -r./tools/x -e 'puts 1'",
        "ruby --enable=gems -e 'puts 1'",
        "ruby -e 'p 1?' -r./tools/x",
        "ruby -e 'p 1?' $S",
    ]);
}

#[test]
fn a_token_expression_stands_only_where_a_variable_may_and_in_a_copies_target() {
    reads(&[
        "cp tmp/report.json tmp/report-a-${{ job.check_run_id }}.json",
        "mv tmp/r.json \"tmp/r-${{ github.run_id }}-${{ github.run_attempt }}.json\"",
        "install -m 644 tmp/r.json tmp/r-${{ github.sha }}.json",
        "echo x > tmp/${{ GITHUB.RUN_ID }}.log",
        "echo ${{ runner.os }} ${{ github.job }}",
        "X=${{ github.sha }}",
    ]);
    refuses(&[
        "sh tools/${{ runner.os }}.sh",
        "${{ github.sha }}",
        "make ${{ runner.os }}",
        "cp ${{ github.sha }} b",
        "cp -t ${{ github.sha }} a",
        "cp -t tmp a ${{ github.sha }}",
        // #488's review: a token-named write can't be matched against what runs later.
        "curl -sSf https://example.com/x > out-${{ github.job }}.log; sh out-test.log",
        "echo x > out-${{ runner.os }}.sh; sh out-Linux.sh",
        "cp tools/a out-${{ github.event_name }}.sh\nsh out-push.sh",
        // Outside the project a name is carried to later steps, so it must be exact.
        "echo x > /tmp/out-${{ github.job }}.sh",
        "echo x > \"$RUNNER_TEMP/out-${{ github.job }}.sh\"",
        "cp -at ${{ github.sha }} a",
        "cp --target-directory=${{ github.sha }} a",
        "cp a tmp/${{ github.ref }}",
        "cp a tmp/${{ github.head_ref }}",
        "cp a tmp/${{ github.event.pull_request.title }}",
        "cp a tmp/$X-${{ github.sha }}",
        "cp a '/etc/apt/${{ runner.os }}'",
        "cp a /etc/apt/apt.conf.d/${{ runner.os }}",
        "cp a ~/.${{ runner.os }}rc",
        "ln -s a ${{ github.sha }}",
        "echo 'a ${{ github.sha }}'",
    ]);
}
