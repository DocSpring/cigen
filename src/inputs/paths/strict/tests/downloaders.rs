//! #634: downloaders cigen didn't model. Copies from cloud storage, aria2c, HTTPie and axel are
//! writes of the files or folders they name, and refused outside the project; any other program
//! given a URL and a place to write it is refused, since cigen can't tell where it writes.

use super::refused;

const OUTSIDE: &str = "a download to";
const UNLISTED: &str = "a download by a program cigen doesn't model";

#[test]
fn a_download_outside_the_project_by_a_downloader_cigen_now_models_counts() {
    for step in [
        "aria2c -d /usr/local/bin https://example.com/tool",
        "aria2c --dir=/usr/local/bin https://example.com/tool",
        "aria2c -o ~/.npmrc https://example.com/npmrc",
        "http --download -o ~/.npmrc https://example.com/npmrc",
        "https -d --output=/etc/apt/apt.conf.d/99x https://example.com/x",
        "xh --download -o ~/.npmrc https://example.com/npmrc",
        "axel -o /usr/local/bin/tool https://example.com/tool",
        "aws s3 cp s3://bucket/tool /usr/local/bin/tool",
        "aws s3 cp --recursive s3://bucket/tools ~/.local/bin",
        "aws s3 sync s3://bucket/ ~/.config/tool --region us-east-1",
        "aws --profile ci s3 cp s3://bucket/npmrc ~/.npmrc",
        "gsutil -m cp -r gs://bucket/tools /opt/tools",
        "gsutil rsync -r gs://bucket/tools ~/.local/bin",
        "gcloud storage cp gs://bucket/npmrc ~/.npmrc",
        "rclone copy remote:bucket ~/.config/tool",
        "rclone copyto remote:bucket/hosts /etc/hosts.d/x",
        "rclone sync --transfers 8 :s3:bucket /opt/x",
        "rclone copyurl https://example.com/tool /usr/local/bin/tool",
        "azcopy copy https://example.blob.core.windows.net/c/tool /usr/local/bin/tool",
        "az storage blob download -c c -n tool -f /usr/local/bin/tool",
        "az storage blob download-batch -s c --destination ~/.local/bin",
        "az storage file download --share-name s -p tool --dest=/opt/tool",
    ] {
        let why = refused(step);
        assert!(
            why.as_deref().is_some_and(|why| why.starts_with(OUTSIDE)),
            "{step}: {why:?}"
        );
    }
}

#[test]
fn an_upload_a_copy_between_buckets_or_into_temp_space_writes_nothing_outside() {
    for step in [
        "aws s3 cp dist s3://bucket/dist --recursive",
        "aws s3 sync ./site s3://bucket --delete",
        "aws s3 cp s3://a/x s3://b/x",
        "gsutil -m rsync -r site gs://bucket",
        "gcloud storage cp report.xml gs://bucket/",
        "rclone copy dist remote:bucket",
        "rclone sync dist remote:bucket --transfers 8",
        "azcopy copy dist https://example.blob.core.windows.net/c --recursive",
        "az storage blob upload -c c -f dist/x -n x",
        "aws s3 cp s3://bucket/x.tgz /tmp/x.tgz",
        "rclone copy remote:bucket /tmp/x",
        "az storage blob download -c c -n x -f /tmp/x",
    ] {
        assert_eq!(refused(step), None, "{step}");
    }
}

#[test]
fn a_download_into_the_project_by_a_cloud_copy_is_a_write() {
    for step in [
        "aws s3 sync s3://bucket/ ci/\nbash ci/gen.sh",
        "rclone copy remote:bucket ci\nbash ci/gen.sh",
        "rclone copyto remote:bucket/hosts ci/hosts\nbash ci/gen.sh",
        "azcopy copy https://example.com/hosts ci/hosts\nbash ci/gen.sh",
        "az storage blob download -c c -n hosts -f ci/hosts\nbash ci/gen.sh",
        "gsutil cp gs://bucket/gen.sh ci/gen.sh\nbash ci/gen.sh",
        "gcloud storage cp gs://bucket/gen.sh ci/gen.sh\nbash ci/gen.sh",
        "axel -o ci/gen.sh https://example.com/gen.sh\nbash ci/gen.sh",
    ] {
        assert!(refused(step).is_some(), "{step}");
    }
    // An upload leaves the step free to run what it holds.
    assert_eq!(
        refused("aws s3 sync ci/ s3://bucket/\nbash ci/gen.sh"),
        None
    );
}

#[test]
fn a_program_cigen_doesnt_model_given_a_url_and_a_place_to_write_is_refused() {
    for step in [
        "helm pull https://example.com/chart.tgz -d charts",
        "tool fetch --output ci/x https://example.com/x",
        "tool fetch --output=ci/x https://example.com/x",
        "tool get -O ~/.npmrc https://example.com/npmrc",
        "tool --dest /usr/local/bin https://example.com/tool",
        "npx degit https://github.com/o/r ci",
        "lftp -c get https://example.com/x -o ci/x",
        "python3 fetch.py https://example.com/x ci/x",
        // #667's first review: clusters, attached values, options between, long output names,
        // and an unmodelled subcommand of a program cigen models some of.
        "wget2x -qO ci/x https://example.com/x",
        "tool -Oci/x https://example.com/x",
        "tool -v https://example.com/x ci/x",
        "tool https://example.com/x -v ci/x",
        "npx degit --force https://github.com/o/r ci",
        "tool --out-file ci/x https://example.com/x",
        "tool --save-to=ci/x https://example.com/x",
        "az storage copy -s https://example.com/x -d ci/x",
        "aws ecr get-login-password https://example.com x",
        // Over-refusals the rule accepts: it can't tell a later word from a destination.
        "cosign verify-blob --certificate-identity https://github.com/o/r file",
        "gh pr comment https://github.com/o/r/pull/1 --body done",
        "kubectl --server=https://k8s.example.com get pods",
        "lychee https://example.com docs",
        "npx wait-on https://example.com tools",
    ] {
        let why = refused(step);
        assert!(
            why.as_deref().is_some_and(|why| why.starts_with(UNLISTED)),
            "{step}: {why:?}"
        );
    }
}

#[test]
fn a_url_alone_or_as_an_option_value_writes_nothing() {
    for step in [
        "npm install https://example.com/x.tgz",
        "helm repo add stable https://charts.example.com",
        "pip install -i https://example.com/simple pkg",
        "echo see https://example.com now",
        "grep https://example.com README.md",
        "sed s,https://a,b, README.md",
        "docker build -t x https://github.com/o/r.git",
        "git fetch https://github.com/o/r main",
        "gh release download v1 -p x -D ci",
        "go get https://example.com/x",
        "cargo install --git https://github.com/o/r tool",
        "pip install https://example.com/x.whl other",
    ] {
        assert_eq!(refused(step), None, "{step}");
    }
}

#[test]
fn a_local_socket_or_file_is_no_url() {
    for step in [
        "tool -H=unix:///d.sock fetch ci",
        "tool --host unix:///var/run/d.sock ci/x",
        "tool -H npipe:////./pipe/d ci/x",
        "tool file:///tmp/x ci/x",
    ] {
        let why = refused(step);
        assert!(
            !why.as_deref().is_some_and(|why| why.starts_with(UNLISTED)),
            "{step}: {why:?}"
        );
    }
}
