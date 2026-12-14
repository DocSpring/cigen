//! The manifest a pack writes as its tar's last member (#741): every other member and their
//! count. tar unpacks a tar cut at a member boundary without an error, so the unpack checks the
//! manifest before extracting anything and fails closed. Corruption inside a member is left to
//! the cache's compression checksums.
use super::*;

pub(super) const MANIFEST: &str = ".cigen-outputs-manifest";

/// Appends the manifest the pack writes as a tar's last member: every member and their count.
pub(super) fn seal(tar: &Path) {
    let names = members(tar);
    let dir = tempfile::tempdir().unwrap();
    let mut text: String = names.iter().map(|name| format!("{name}\n")).collect();
    text.push_str(&format!("members {}\n", names.len()));
    std::fs::write(dir.path().join(MANIFEST), text).unwrap();
    let status = Command::new("tar")
        .arg("-rf")
        .arg(tar)
        .arg("-C")
        .arg(dir.path())
        .arg(MANIFEST)
        .status()
        .unwrap();
    assert!(status.success());
}

/// The tar's members in order, its manifest last.
pub(super) fn members(tar: &Path) -> Vec<String> {
    let output = Command::new("tar").arg("-tf").arg(tar).output().unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(String::from)
        .collect()
}

/// Unpacks this run's tar of `build`'s outputs (`public`), as a job whose producer ran.
fn unpack_ran(scratch: &Scratch) -> Output {
    scratch.bash(
        super::super::unpack(),
        &[
            ("CIGEN_JOB", "test"),
            ("CIGEN_PRODUCER", "build"),
            ("CIGEN_OUTPUTS", "public\n"),
            ("CIGEN_SKIPPED", ""),
            ("CIGEN_HASH", "h1"),
            ("CIGEN_KEY", ""),
            ("CIGEN_RESTORED", ""),
        ],
    )
}

/// A scratch repository whose `build` packed three files under `public`.
fn packed() -> Scratch {
    let scratch = Scratch::new();
    for name in ["a", "b", "c"] {
        scratch.write(&format!("public/{name}.js"), &format!("{name}\n"));
    }
    let output = scratch.pack("public\n");
    assert!(output.status.success(), "{output:?}");
    for name in ["a", "b", "c"] {
        std::fs::remove_file(scratch.repo().join(format!("public/{name}.js"))).unwrap();
    }
    scratch
}

/// The byte offset of each member's header in `tar`: each header gives its member's size in
/// octal, and the data is padded to 512-byte blocks.
fn boundaries(tar: &Path) -> Vec<usize> {
    let bytes = std::fs::read(tar).unwrap();
    let mut offsets = Vec::new();
    let mut at = 0;
    while at + 512 <= bytes.len() && bytes[at] != 0 {
        offsets.push(at);
        let size = std::str::from_utf8(&bytes[at + 124..at + 136])
            .unwrap()
            .trim_matches(|c: char| c == '\0' || c == ' ');
        let size = usize::from_str_radix(size, 8).unwrap();
        at += 512 + size.div_ceil(512) * 512;
    }
    offsets
}

fn cut(tar: &Path, length: usize) {
    let bytes = std::fs::read(tar).unwrap();
    std::fs::write(tar, &bytes[..length]).unwrap();
}

#[test]
fn the_manifest_is_the_last_member_and_lists_the_rest() {
    let scratch = packed();
    let names = members(&scratch.packed());
    assert_eq!(names.last().map(String::as_str), Some(MANIFEST));
    let output = Command::new("tar")
        .arg("-xOf")
        .arg(scratch.packed())
        .arg(MANIFEST)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "public/a.js\npublic/b.js\npublic/c.js\nmembers 3\n"
    );
    let output = unpack_ran(&scratch);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(scratch.read("public/c.js"), "c\n");
    // The manifest stays out of the checkout.
    assert!(!scratch.repo().join(MANIFEST).exists());
}

/// A tar cut at any member boundary, the manifest's included, unpacks nothing and fails.
#[test]
fn a_tar_cut_at_any_member_boundary_fails() {
    let offsets = boundaries(&packed().packed());
    assert_eq!(offsets.len(), 4, "three files and the manifest");
    for &offset in &offsets[1..] {
        let scratch = packed();
        cut(&scratch.packed(), offset);
        let output = unpack_ran(&scratch);
        assert!(!output.status.success(), "cut at {offset}: {output:?}");
        says(
            &output,
            "its run artifact (cigen-outputs-build) is incomplete",
        );
        assert!(
            !scratch.repo().join("public/a.js").exists(),
            "cut at {offset}"
        );
    }
}

/// A tar cut inside a member's data is one tar can't read.
#[test]
fn a_tar_cut_inside_a_member_fails() {
    let scratch = packed();
    let offsets = boundaries(&scratch.packed());
    cut(&scratch.packed(), offsets[1] + 512 + 100);
    let output = unpack_ran(&scratch);
    assert!(!output.status.success(), "{output:?}");
    assert!(!scratch.repo().join("public/a.js").exists());
}

#[test]
fn a_tar_without_a_manifest_fails() {
    let scratch = packed();
    let offsets = boundaries(&scratch.packed());
    let bytes = std::fs::read(scratch.packed()).unwrap();
    // Everything but the manifest, with the end-of-archive blocks tar writes.
    let mut whole = bytes[..offsets[3]].to_vec();
    whole.extend([0; 1024]);
    std::fs::write(scratch.packed(), whole).unwrap();
    let output = unpack_ran(&scratch);
    assert!(!output.status.success(), "{output:?}");
    says(&output, "is incomplete");
}

/// A member added after the manifest, or before it, doesn't match what the producer packed.
#[test]
fn a_tar_with_an_extra_member_fails() {
    let extra = |scratch: &Scratch| {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("public")).unwrap();
        std::fs::write(dir.path().join("public/x.js"), "x\n").unwrap();
        let status = Command::new("tar")
            .arg("-rf")
            .arg(scratch.packed())
            .arg("-C")
            .arg(dir.path())
            .arg("public/x.js")
            .status()
            .unwrap();
        assert!(status.success());
    };
    let after = packed();
    extra(&after);
    let output = unpack_ran(&after);
    assert!(!output.status.success(), "{output:?}");
    says(&output, "is incomplete");

    // Before: the manifest of the three files, then a tar of four sealed with it.
    let before = packed();
    let manifest = Command::new("tar")
        .arg("-xOf")
        .arg(before.packed())
        .arg(MANIFEST)
        .output()
        .unwrap()
        .stdout;
    let offsets = boundaries(&before.packed());
    let bytes = std::fs::read(before.packed()).unwrap();
    let mut files = bytes[..offsets[3]].to_vec();
    files.extend([0; 1024]);
    std::fs::write(before.packed(), files).unwrap();
    extra(&before);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(MANIFEST), manifest).unwrap();
    let status = Command::new("tar")
        .arg("-rf")
        .arg(before.packed())
        .arg("-C")
        .arg(dir.path())
        .arg(MANIFEST)
        .status()
        .unwrap();
    assert!(status.success());
    let output = unpack_ran(&before);
    assert!(!output.status.success(), "{output:?}");
    says(&output, "doesn't hold what the producer packed");
    assert!(!before.repo().join("public/a.js").exists());
}

/// tar lists a non-ASCII name differently by locale, so a producer and a dependent in different
/// locales (CircleCI images differ in whether they set `LANG`) still agree on the manifest.
#[test]
fn a_non_ascii_name_unpacks_across_locales() {
    for (packed_in, unpacked_in) in [("C.UTF-8", "C"), ("C", "C.UTF-8")] {
        let scratch = Scratch::new();
        scratch.write("public/café.txt", "crème\n");
        let output = scratch.bash(
            super::super::pack(),
            &[
                ("CIGEN_JOB", "build"),
                ("CIGEN_OUTPUTS", "public\n"),
                ("LC_ALL", packed_in),
            ],
        );
        assert!(output.status.success(), "{packed_in}: {output:?}");
        std::fs::remove_file(scratch.repo().join("public/café.txt")).unwrap();
        let output = scratch.bash(
            super::super::unpack(),
            &[
                ("CIGEN_JOB", "test"),
                ("CIGEN_PRODUCER", "build"),
                ("CIGEN_OUTPUTS", "public\n"),
                ("CIGEN_SKIPPED", ""),
                ("CIGEN_HASH", "h1"),
                ("CIGEN_KEY", ""),
                ("CIGEN_RESTORED", ""),
                ("LC_ALL", unpacked_in),
            ],
        );
        assert!(
            output.status.success(),
            "{packed_in} to {unpacked_in}: {output:?}"
        );
        assert_eq!(scratch.read("public/café.txt"), "crème\n");
    }
}

/// The pack leaves no directory of its own behind in the temp folder.
#[test]
fn the_pack_leaves_no_temp_directory() {
    let scratch = Scratch::new();
    scratch.write("public/app.js", "app\n");
    let temp = scratch.path("tmp");
    std::fs::create_dir_all(&temp).unwrap();
    let output = scratch.bash(
        super::super::pack(),
        &[
            ("CIGEN_JOB", "build"),
            ("CIGEN_OUTPUTS", "public\n"),
            ("TMPDIR", temp.to_str().unwrap()),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let left: Vec<_> = std::fs::read_dir(&temp)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_dir())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}
