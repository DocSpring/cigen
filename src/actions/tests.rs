use super::*;

/// The table parses as YAML the way GitHub reads it, and every step's `id` and `uses` came
/// through build.rs.
#[test]
fn the_table_is_the_action_file() {
    let file: serde_yaml::Value = serde_yaml::from_str(include_str!("action.yml")).unwrap();
    let steps = file["runs"]["steps"].as_sequence().unwrap();
    assert_eq!(steps.len(), ALL.len());
    for (step, (role, uses, tag)) in steps.iter().zip(ALL) {
        assert_eq!(step["id"].as_str(), Some(*role));
        assert_eq!(step["uses"].as_str(), Some(*uses));
        assert!(tag.starts_with('v'), "{role}: {tag}");
        let sha = uses.rsplit_once('@').unwrap().1;
        assert_eq!(sha.len(), 40, "{role}");
    }
    assert_eq!(tag_of(CHECKOUT), Some(CHECKOUT_TAG));
    assert_eq!(tag_of("actions/checkout@v4"), None);
}

/// A bump changes the pins of the jobs whose steps use that action, and no other job's.
#[test]
fn a_bump_reaches_only_the_jobs_that_use_it() {
    let node_module =
        format!("{{\"expansions\":{{\"github\":{{\"before\":[{{\"uses\":\"{SETUP_NODE}\"}}]}}}}}}");
    let mut bumped: Vec<Pin> = ALL.to_vec();
    for pin in &mut bumped {
        if pin.0 == "setup_node" {
            pin.1 = "actions/setup-node@0000000000000000000000000000000000000000";
        }
    }
    let node_job = |table: &[Pin]| used_by(table, true, &[node_module.as_str()]);
    let plain_job = |table: &[Pin]| used_by(table, true, &[]);
    assert_ne!(node_job(ALL), node_job(&bumped));
    assert_eq!(plain_job(ALL), plain_job(&bumped));
    assert_eq!(
        node_job(ALL).iter().map(|pin| pin.0).collect::<Vec<_>>(),
        ["checkout", "setup_node"]
    );
    // `actions/cache@` isn't `actions/cache/restore@`.
    let restore_only = format!("\"uses\":\"{CACHE_RESTORE}\"");
    assert_eq!(
        used_by(ALL, false, &[restore_only.as_str()])
            .iter()
            .map(|pin| pin.0)
            .collect::<Vec<_>>(),
        ["cache_restore"]
    );
    // No GitHub workflow, no checkout pin.
    assert!(used_by(ALL, false, &[]).is_empty());
}
