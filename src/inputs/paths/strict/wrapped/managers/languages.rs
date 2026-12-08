//! Languages' package managers and toolchains: npm, pip, bundler, cargo, go and their kin.

use super::Manager;

pub(super) const MANAGERS: &[Manager] = &[
    Manager {
        names: "npm",
        subcommands: "install i ci add uninstall remove rm un update up upgrade audit outdated ls \
            list ll la view v info show pack publish version config c get set cache prune dedupe \
            ddp link ln unlink login logout whoami ping search owner token doctor fund root prefix \
            bin help test t tst start stop restart rebuild rb install-test it install-ci-test cit \
            sbom query pkg explain why diff shrinkwrap deprecate dist-tag access org team star \
            unstar stars repo docs bugs",
        valued: "--prefix -w --workspace --loglevel --registry --cache",
    },
    Manager {
        names: "pnpm",
        subcommands: "install i add remove rm uninstall un update up upgrade link ln unlink import \
            rebuild rb prune fetch install-test it dedupe audit list ls ll la outdated why \
            licenses publish pack test t tst start store root bin config c get set setup deploy \
            init patch patch-commit",
        valued: "--filter -F --dir -C --workspace-dir --loglevel --reporter",
    },
    Manager {
        names: "yarn",
        subcommands: "install add remove upgrade up info why list audit cache config init pack \
            publish version versions login logout link unlink outdated owner tag team licenses \
            check autoclean policies set plugin constraints dedupe npm test start",
        valued: "--cwd",
    },
    Manager {
        names: "bun",
        subcommands: "install i add a remove rm update outdated link unlink pm build test upgrade \
            init publish audit info patch",
        valued: "--cwd",
    },
    Manager {
        names: "corepack",
        subcommands: "enable disable prepare install use up pack",
        valued: "",
    },
    Manager {
        names: "volta",
        subcommands: "install uninstall pin list fetch setup which completions help",
        valued: "",
    },
    Manager {
        names: "pip pip3",
        subcommands: "install uninstall download freeze inspect list show check config search \
            cache index wheel hash completion debug help",
        valued: "",
    },
    Manager {
        names: "pipx",
        subcommands: "install inject uninject upgrade upgrade-all uninstall uninstall-all \
            reinstall reinstall-all list ensurepath environment completions interpreter pin unpin",
        valued: "",
    },
    Manager {
        names: "uv",
        subcommands: "pip venv sync lock add remove build publish cache python self version tree \
            export init help",
        valued: "--directory --project",
    },
    Manager {
        names: "poetry",
        subcommands: "install add remove update lock build publish check show version config init \
            new env export source cache search self about list sync debug help",
        valued: "-C --directory -P --project",
    },
    Manager {
        names: "pdm",
        subcommands: "install add remove update lock build publish sync list show info init config \
            cache venv export import outdated self fix use python",
        valued: "",
    },
    Manager {
        names: "hatch",
        subcommands: "build publish version clean new dep project python status config fmt test",
        valued: "",
    },
    Manager {
        names: "rye",
        subcommands: "sync lock add remove build publish fetch pin init install uninstall list \
            show toolchain tools self version config fmt lint test",
        valued: "",
    },
    Manager {
        names: "conda mamba micromamba",
        subcommands: "install create update upgrade remove uninstall list info search config clean \
            env init package compare rename notices doctor export",
        valued: "",
    },
    Manager {
        names: "bundle bundler",
        subcommands: "install update cache package pack check config show outdated list lock add \
            remove binstubs platform info init gem doctor clean licenses fund version help",
        valued: "",
    },
    Manager {
        names: "gem",
        subcommands: "install uninstall update list query search info specification contents \
            dependency environment fetch cleanup build push owner yank sources pristine which \
            check lock outdated help signin signout cert",
        valued: "",
    },
    Manager {
        names: "cargo",
        subcommands: "build b check c test t bench clean doc d fetch fix generate-lockfile init \
            install locate-project login logout metadata new owner package pkgid publish \
            read-manifest remove add report rustc rustdoc search tree uninstall update vendor \
            verify-project version yank help clippy fmt nextest llvm-cov deny audit binstall \
            insta semver-checks about outdated upgrade sort dist tarpaulin msrv",
        valued: "-C -Z --color",
    },
    Manager {
        names: "rustup",
        subcommands: "install uninstall update check default toolchain target component override \
            show self set completions which help",
        valued: "",
    },
    Manager {
        names: "go",
        subcommands: "build clean doc env fix fmt get install list mod work test version vet bug \
            help telemetry",
        valued: "-C",
    },
    Manager {
        names: "opam",
        subcommands: "init install remove uninstall reinstall update upgrade switch list show info \
            pin unpin repository repo source config env var option lock clean depext tree why",
        valued: "",
    },
    Manager {
        names: "stack",
        subcommands: "build install test bench haddock new init setup path ls unpack update upgrade \
            upload sdist dot clean purge query list config ide templates uninstall",
        valued: "",
    },
    Manager {
        names: "cabal",
        subcommands: "update install build test bench configure freeze gen-bounds outdated haddock \
            check sdist upload report init list info fetch get unpack clean target v2-build \
            v2-test v2-install v2-configure v2-update new-build",
        valued: "",
    },
    Manager {
        names: "luarocks",
        subcommands: "install remove list search show make build pack upload config download lint \
            new_version path purge test unpack which write_rockspec init",
        valued: "",
    },
    Manager {
        names: "dotnet",
        subcommands: "build test restore publish pack clean new add remove list sln nuget msbuild \
            format workload sdk store vstest tool help dev-certs user-secrets --info --version \
            --list-sdks",
        valued: "",
    },
    Manager {
        names: "nuget",
        subcommands: "install restore pack push update add delete list locals sources config \
            setapikey spec help verify sign init",
        valued: "",
    },
    Manager {
        names: "composer",
        subcommands: "install i update u upgrade require r remove rm dump-autoload dumpautoload \
            validate show info outdated licenses audit diagnose config clear-cache clearcache \
            depends why why-not prohibits fund search self-update selfupdate status archive \
            check-platform-reqs bump reinstall init",
        valued: "",
    },
    Manager {
        names: "swift",
        subcommands: "build test package",
        valued: "",
    },
    Manager {
        names: "pod",
        subcommands: "install update init repo outdated deintegrate lib spec search cache env list \
            setup trunk",
        valued: "",
    },
    Manager {
        names: "flutter",
        subcommands: "pub build test analyze clean create doctor format gen-l10n precache upgrade \
            channel config devices install packages assemble",
        valued: "",
    },
    Manager {
        names: "dart",
        subcommands: "pub analyze compile create doc fix format info test",
        valued: "",
    },
];
