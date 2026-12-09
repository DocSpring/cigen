//! On GitHub, the browser cache is restored on every ref and saved only on `save_branch` under a
//! trusted trigger, right after the install; `"*"` lets every branch save, and CircleCI refuses it.
use super::*;
use crate::github_events::recording_event;

#[test]
fn only_save_branch_saves_the_browsers() {
    let dir = project(PNPM_PROJECT);
    let save = |params: &str| {
        let steps = playwright(params, &dir)
            .unwrap()
            .expand("github")
            .unwrap()
            .before;
        let Step::Uses(save) = find(&steps, "Save Playwright's browsers") else {
            panic!()
        };
        let Step::Uses(restore) = find(&steps, "Restore Playwright's browsers") else {
            panic!()
        };
        // The same key and path, so the save writes what the next restore asks for.
        assert_eq!(save.with["key"], restore.with["key"]);
        assert_eq!(save.with["path"], restore.with["path"]);
        assert_eq!(
            names(&steps).last().map(String::as_str),
            Some("Save Playwright's browsers")
        );
        condition(find(&steps, "Save Playwright's browsers")).unwrap()
    };
    let tail = format!(
        "{} && steps.playwright_browsers.outputs.cache-hit != 'true'",
        recording_event()
    );
    assert_eq!(
        save("{}"),
        format!(
            "(github.event_name == 'schedule' || github.ref == format('refs/heads/{{0}}', github.event.repository.default_branch)) && {tail}"
        )
    );
    assert_eq!(
        save("{save_branch: main}"),
        format!("github.ref == 'refs/heads/main' && {tail}")
    );
    assert_eq!(
        save("{save_branch: release/stable}"),
        format!("github.ref == 'refs/heads/release/stable' && {tail}")
    );
    assert_eq!(save("{save_branch: '*'}"), tail);
}

#[test]
fn every_branch_saving_is_for_github_only() {
    let dir = project(PNPM_PROJECT);
    let module = playwright("{save_branch: '*'}", &dir).unwrap();
    let steps = module.expand("github").unwrap().before;
    assert_eq!(
        condition(find(&steps, "Save Playwright's system packages")).as_deref(),
        Some(
            format!(
                "runner.os == 'Linux' && {} && steps.playwright_debs_prune.outputs.count != '0' && steps.playwright_debs.outputs.cache-matched-key != steps.playwright_debs_prune.outputs.key",
                recording_event()
            )
            .as_str()
        )
    );
    let Err(refused) = module.expand("circleci") else {
        panic!("CircleCI must refuse `save_branch: \"*\"`");
    };
    let refused = format!("{refused:#}");
    assert!(refused.contains("is for GitHub Actions"), "{refused}");
}
