use super::*;

fn rendered(text: &str, wait: bool) -> String {
    render(text, |name| (name == "wait").then_some(wait)).unwrap()
}

#[test]
fn a_section_is_its_text_when_the_parameter_is_true() {
    let text = "./bin/release --env staging<<# parameters.wait >> --wait<</ parameters.wait >>";
    assert_eq!(rendered(text, true), "./bin/release --env staging --wait");
    assert_eq!(rendered(text, false), "./bin/release --env staging");
    // Spaces are optional, as in CircleCI's own tags.
    let tight = "a<<#parameters.wait>> b<</parameters.wait>>";
    assert_eq!(rendered(tight, true), "a b");
    assert_eq!(rendered(tight, false), "a");
}

#[test]
fn an_inverted_section_is_its_text_when_the_parameter_is_false() {
    let text = "deploy<<^ parameters.wait >> --no-wait<</ parameters.wait >>";
    assert_eq!(rendered(text, true), "deploy");
    assert_eq!(rendered(text, false), "deploy --no-wait");
}

#[test]
fn tags_inside_a_section_are_left_for_the_fill() {
    let text = "a<<# parameters.wait >> << parameters.n >> << pipeline.git.branch >> \\<<x<</ parameters.wait >>";
    assert_eq!(
        rendered(text, true),
        "a << parameters.n >> << pipeline.git.branch >> \\<<x"
    );
    assert_eq!(check(text).unwrap(), ["wait"]);
}

#[test]
fn sections_one_after_another_are_each_rendered() {
    let text = "a<<# parameters.wait >>1<</ parameters.wait >>b<<^ parameters.wait >>2<</ parameters.wait >>";
    assert_eq!(rendered(text, true), "a1b");
    assert_eq!(rendered(text, false), "ab2");
}

#[test]
fn what_cigen_cant_follow_is_refused_by_name() {
    for (text, why) in [
        ("a<<# parameters.wait >> b", "never closed"),
        ("a<</ parameters.wait >>", "isn't open"),
        (
            "<<# parameters.wait >>x<</ parameters.other >>",
            "the one open is `parameters.wait`",
        ),
        (
            "<<# parameters.wait >><<# parameters.other >>x<</ parameters.other >><</ parameters.wait >>",
            "nested",
        ),
        (
            "<<# parameters.wait >>cat <<EOF<</ parameters.wait >>",
            "a `<<` that isn't a tag",
        ),
        (
            "<<# parameters.wait >><<include(a.sh)>><</ parameters.wait >>",
            "`<<include(a.sh)>>`",
        ),
        (
            "<<# pipeline.parameters.wait >>x<</ pipeline.parameters.wait >>",
            "isn't a section tag",
        ),
        ("<<^parameters.wait x>>", "isn't a section tag"),
        ("<<# parameters.wait", "isn't a section tag"),
    ] {
        let error = check(text).unwrap_err();
        assert!(error.contains(why), "{text}: {error}");
        assert!(render(text, |_| Some(true)).is_err(), "{text}");
    }
}

#[test]
fn a_parameter_with_no_boolean_is_refused() {
    let error = render("<<# parameters.wait >>x<</ parameters.wait >>", |_| None).unwrap_err();
    assert!(error.contains("needs a boolean"), "{error}");
}

#[test]
fn a_section_tag_is_never_a_stray_double_angle() {
    for text in [
        "a<<# parameters.wait >>b<</ parameters.wait >>",
        "a<<^ parameters.wait >>b<</ parameters.wait >>",
        // Malformed: refused by `check`, not as a `<<` CircleCI would fail on.
        "a<<^ wait >>",
    ] {
        assert_eq!(crate::templates::untagged(text), None, "{text}");
    }
    assert_eq!(
        crate::templates::section_names(
            "<<# parameters.a >>x<</ parameters.a >><<^ parameters.b >>"
        ),
        ["a", "a", "b"]
    );
}

#[test]
fn github_reads_no_section_tags() {
    // The GitHub provider fills only `<< parameters.x >>`; `<<#` stays the shell's.
    let text = "cat <<# parameters.wait >>";
    assert!(crate::templates::named(text, crate::templates::Rules::GitHub).is_empty());
}
