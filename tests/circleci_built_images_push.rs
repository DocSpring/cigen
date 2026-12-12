//! An image build job that pushes with `docker push "$CIGEN_IMAGE"`, after `docker build` in one
//! step or in a step of its own: under strict reading it generates without `trust_inputs`, hashes
//! the same twice (so it skips on a pass), and a change to its Dockerfile changes its hash.

mod support;

use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci
workflows:
  ci:
    jobs:
      build_base:
        image: cimg/base:current
        inputs:
          - docker/base/**
          - command: sh scripts/image_tag.sh base
            name: BASE_TAG
        image_output: { name: example/base, tag: 'base-{BASE_TAG}-{arch}' }
        steps:
          - setup_remote_docker
          - run: docker build -t \"$CIGEN_IMAGE\" docker/base && docker push \"$CIGEN_IMAGE\"
      build_ci:
        image: cimg/base:current
        needs: [build_base]
        inputs: ['docker/ci/**']
        image_output: { name: example/ci, tag: 'ci-{hash}' }
        steps:
          - setup_remote_docker
          - run: docker build -t \"$CIGEN_IMAGE\" docker/ci
          - run: docker push \"$CIGEN_IMAGE\"
      test:
        image: { built_by: build_ci }
        inputs: ['src/**']
        steps:
          - run: make test
";

fn hash(repo: &FixtureRepo, job: &str) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", job])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_docker_push_of_the_image_hashes_and_skips() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("docker/base/Dockerfile", "FROM alpine\n")
        .write("docker/ci/Dockerfile", "FROM example/base\n")
        .write(
            "scripts/image_tag.sh",
            "cksum < docker/$1/Dockerfile | cut -d ' ' -f 1\n",
        )
        .write("src/main.c", "int main(void) { return 0; }\n")
        .generate();
    repo.commit("initial");
    for job in ["build_base", "build_ci", "test"] {
        let first = hash(&repo, job);
        assert_eq!(first, hash(&repo, job), "{job} hashes the same twice");
    }
    let before = hash(&repo, "build_ci");
    repo.write("docker/ci/Dockerfile", "FROM example/base\nRUN true\n");
    repo.commit("Change the CI image");
    assert_ne!(before, hash(&repo, "build_ci"));
    // The job that builds and pushes in one step.
    let before = hash(&repo, "build_base");
    repo.write("docker/base/Dockerfile", "FROM alpine\nRUN true\n");
    repo.commit("Change the base image");
    assert_ne!(before, hash(&repo, "build_base"));
}
