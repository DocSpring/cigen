//! Uploads that can't take another job's artifact's place. From `actions/upload-artifact` v4 on,
//! an artifact is immutable and its name unique in the run: "Artifact names must be unique since
//! each created artifact is idempotent so multiple jobs cannot modify the same artifact", and
//! "Artifacts created by upload-artifact@v4 are immutable" (the action's README), and a second
//! upload of a name fails unless it sets `overwrite: true` (docs/MIGRATION.md, "Multiple uploads
//! to the same named Artifact"). So such an upload by a job the downloader doesn't need either
//! fails, or comes first and makes the needed job's own upload fail, and with it the needed job:
//! a downloader that runs only when its needs passed never takes it. This reverses #579's
//! "whatever its version or `overwrite`" for those uploads only.

use serde_json::Value;

/// The commits of `actions/upload-artifact`'s v4 and later release tags, to v7.0.2 (11 Dec
/// 2026), so a step pinned to a full SHA reads as v4 or later. A SHA not listed counts as an
/// older release, and [`unlisted_release`] says so.
const RELEASES: &[&str] = &[
    "043fb46d1a93c77aae656e7c1c64a875d1fc6a0a",
    "0b2256b8c012f0828dc542b3febcab082c67f72b",
    "1746f4ab65b179e0ea60a494b83293b640dd5bba",
    "1eb3cb2b3e0f29609092a73eb033bb759a334595",
    "26f96dfa697d77e81fd5907df203aa23a56210a8",
    "330a01c490aca151604b8cf639adc76d48f6c5d4",
    "4cec3d8aa04e39d1a68397de0c4cd6fb9dce8ec1",
    "50769540e7f4bd5e21e526ee35c689e35e0d6874",
    "5d5d22a31266ced268874388b861e4b58bb5c2f3",
    "604373da6381bf24206979c74d06a550515601b9",
    "65462800fd760344b1a7b4382951275a0abb4808",
    "65c4c4a1ddee5b72f698fdd19549f0f0fb45cf08",
    "694cdabd8bdb0f10b2cea11669e1bf5453eed0a6",
    "6f51ac03b9356f520e9adb1b1b7802705f340c2b",
    "834a144ee995460fba8ed112a2fc961b36a5ec5a",
    "84480863f228bb9747b473957fcc9e309aa96097",
    "89ef406dd8d7e03cfd12d9e0a4a378f454709029",
    "b4b15b8c7c6ac21ea08fcf65892d2ee8f75cf882",
    "b7c566a772e6b6bfb58ed0dc250532a479d7789f",
    "bbbca2ddaa5d8feaa63e36b76fdaad77386f024f",
    "c7d193f32edcb7bfad88892161225aeda64e9392",
    "cf430e030ddbb5b0abf93d22962f4752f3646cd9",
    "ea165f8d65b6e75b540449e92b4886f43607fa02",
];

/// Whether `uses` with `with` is an `actions/upload-artifact` upload that can't replace an
/// artifact of the same name: v4 or later (a `v4`… tag, or a release commit listed above), with
/// `overwrite` (in any case) absent or literally false.
pub(super) fn immutable(uses: &str, with: Option<&Value>) -> bool {
    let (action, reference) = uses.trim().split_once('@').unwrap_or((uses.trim(), ""));
    let action = action.trim_end_matches('/').to_ascii_lowercase();
    // Inputs are read in any case, as GitHub reads them; one set in two cases can't be read.
    let Ok(inputs) = crate::action_inputs::json_inputs(with) else {
        return false;
    };
    let never_overwrites = match inputs.get("overwrite").copied() {
        None | Some(Value::Bool(false)) => true,
        Some(Value::String(text)) => text.trim() == "false",
        Some(_) => false,
    };
    action == "actions/upload-artifact" && never_overwrites && v4_or_later(reference.trim())
}

/// The release table's newest release, which [`unlisted_release`]'s note names.
pub const NEWEST: &str = "v7.0.2 (11 Dec 2026)";

/// The commit `uses` pins `actions/upload-artifact` to, when it isn't one of the releases cigen
/// lists: a newer release (a Renovate bump) reads as an older one until cigen lists it.
pub(super) fn unlisted_release(uses: &str) -> Option<&str> {
    let (action, reference) = uses.trim().split_once('@')?;
    let reference = reference.trim();
    let pinned = reference.len() == 40 && reference.chars().all(|c| c.is_ascii_hexdigit());
    let upload = action
        .trim_end_matches('/')
        .eq_ignore_ascii_case("actions/upload-artifact");
    (upload && pinned && !RELEASES.contains(&reference.to_ascii_lowercase().as_str()))
        .then_some(reference)
}

/// Whether the ref `reference` names release v4 or later: a tag `vN`, `vN.M` or `vN.M.P` with N
/// at least 4, or one of the release commits.
fn v4_or_later(reference: &str) -> bool {
    if reference.len() == 40 && reference.chars().all(|c| c.is_ascii_hexdigit()) {
        return RELEASES.contains(&reference.to_ascii_lowercase().as_str());
    }
    let Some(version) = reference.strip_prefix('v') else {
        return false;
    };
    let mut parts = version.split('.');
    let numeric = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    let major = parts.next().filter(|part| numeric(part));
    major
        .and_then(|major| major.parse::<u32>().ok())
        .is_some_and(|major| major >= 4)
        && parts.all(numeric)
        && version.split('.').count() <= 3
}

#[cfg(test)]
mod tests {
    use super::immutable;
    use serde_json::json;

    #[test]
    fn v4_and_later_without_overwrite_are_immutable() {
        for uses in [
            "actions/upload-artifact@v4",
            "actions/upload-artifact@v4.6.2",
            "actions/upload-artifact@v7",
            "Actions/Upload-Artifact@v5.0.0",
            "actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02",
            "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9",
        ] {
            assert!(immutable(uses, None), "{uses}");
            assert!(
                immutable(uses, Some(&json!({"overwrite": false}))),
                "{uses}"
            );
            assert!(
                immutable(uses, Some(&json!({"overwrite": "false"}))),
                "{uses}"
            );
        }
    }

    #[test]
    fn older_unknown_or_overwriting_uploads_may_replace() {
        for uses in [
            "actions/upload-artifact@v3",
            "actions/upload-artifact@v3.1.3",
            "actions/upload-artifact@main",
            "actions/upload-artifact@v4-beta",
            "actions/upload-artifact@v4.x",
            "actions/upload-artifact@0123456789abcdef0123456789abcdef01234567",
            "actions/upload-artifact",
            "actions/upload-artifact/merge@v4",
            "someone/upload-artifact@v4",
        ] {
            assert!(!immutable(uses, None), "{uses}");
        }
        for overwrite in [json!(true), json!("true"), json!("${{ inputs.overwrite }}")] {
            let with = json!({ "overwrite": overwrite });
            assert!(
                !immutable("actions/upload-artifact@v4", Some(&with)),
                "{with}"
            );
        }
        // GitHub reads inputs in any case; one set in two cases can't be read.
        let capital = json!({ "Overwrite": true });
        assert!(!immutable("actions/upload-artifact@v4", Some(&capital)));
        let twice = json!({ "overwrite": false, "OVERWRITE": true });
        assert!(!immutable("actions/upload-artifact@v4", Some(&twice)));
    }

    #[test]
    fn only_an_unlisted_commit_of_upload_artifact_is_noted() {
        use super::unlisted_release;
        let unknown = "actions/upload-artifact@0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            unlisted_release(unknown),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        let capitals = "Actions/Upload-Artifact@0123456789ABCDEF0123456789ABCDEF01234567";
        assert!(unlisted_release(capitals).is_some());
        for listed in [
            "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9",
            "actions/upload-artifact@v7",
            "actions/upload-artifact@v3",
            "actions/download-artifact@0123456789abcdef0123456789abcdef01234567",
            "./upload-artifact",
        ] {
            assert_eq!(unlisted_release(listed), None, "{listed}");
        }
    }
}
