use super::*;

fn unhashable() -> FloatingPin {
    FloatingPin::unhashable("`vendor/x.tgz`, which git doesn't track".to_string())
}

/// Every source, replay's `--no-resolve` included, hashes an unhashable pin as a value used
/// once: under `Fixed` a constant would let replay count a skip the job could never make.
#[test]
fn an_unhashable_pin_is_used_once_from_every_source() {
    let channels = Rc::new(ReplayChannels::default());
    let sources = [
        ("live", Source::Live),
        (
            "as of",
            Source::AsOf {
                date: "2025-01-01".to_string(),
                channels: channels.clone(),
            },
        ),
        ("fixed", Source::Fixed { channels }),
    ];
    for (name, source) in sources {
        let (first, second) =
            with_source(source, || (resolve(&unhashable()), resolve(&unhashable())));
        assert!(first.value.starts_with("unresolved "), "{name}: {first:?}");
        assert_ne!(first.value, second.value, "{name}: each hash is used once");
        assert_eq!(
            first.described,
            "`vendor/x.tgz`, which git doesn't track; this hash is used once and the job runs",
            "{name}"
        );
    }
    assert!(hashed_a_value_used_once());
}
