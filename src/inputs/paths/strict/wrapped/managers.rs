//! Package managers, version managers and build tools, read positively. Their words are
//! subcommands, packages and targets, but a subcommand may run a program named after it
//! (`npm exec`, `bundle exec` and its abbreviations `e`, `ex` and `exe`, `pnpm dlx`), and some
//! run an unknown word as a program (`pnpm cp …`, `yarn cp …`, `gh <extension>`). So a manager
//! is trusted only when its first word that isn't an option is a subcommand on its own table,
//! matched exactly, and no word is `exec`, `run`, `x` or `dlx`; otherwise it counts as a wrapper
//! and each program named after it is read. A build tool's words are targets, read from files
//! cigen hashes: it is trusted unless a word runs a program.
//!
//! Options that run a program are refused whatever the subcommand: `cmake -E` with a command
//! not on [`CMAKE_E`], go's `-exec`, `-toolexec` and `-vettool`, cargo's `--config`, `gh alias
//! set --shell`, maven's `exec:` goals, apt's `-o` and `-c` (`APT::Update::Post-Invoke`,
//! `DPkg::Pre-Invoke`), npm's `--script-shell` and `--node-options`, helm's `--post-renderer`
//! and pacman's `--hookdir` and `--config`.

use super::super::Refusal;
use super::super::lex::Word;

/// What a manager with its arguments does.
pub(super) enum Read<'a> {
    /// Not a manager or build tool.
    Other,
    /// It runs no program named among its arguments.
    Trusted,
    /// It may run each program named after it.
    Wraps,
    /// It runs this text as a shell's (`bun exec '…'`).
    Text(&'a str),
}

/// A manager's names, its subcommands that run no program named after them, and its options
/// before the subcommand that take the next word as their value: each a list split on spaces.
struct Manager {
    names: &'static str,
    subcommands: &'static str,
    valued: &'static str,
}

const MANAGERS: &[Manager] = &[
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
        names: "apt-get apt aptitude",
        subcommands: "update upgrade install remove purge autoremove autoclean clean dist-upgrade \
            full-upgrade build-dep source download check satisfy list search show policy \
            changelog markauto hold unhold",
        valued: "-t -o --option",
    },
    Manager {
        names: "dnf yum",
        subcommands: "install remove erase update upgrade makecache clean info list search \
            provides groupinstall group module config-manager repolist check-update reinstall \
            downgrade autoremove distro-sync builddep download",
        valued: "",
    },
    Manager {
        names: "apk",
        subcommands: "add del update upgrade info search fix cache index fetch verify stats policy \
            list version audit manifest",
        valued: "",
    },
    Manager {
        names: "zypper",
        subcommands: "install in remove rm refresh ref update up dist-upgrade dup search se info \
            addrepo ar removerepo rr clean patch list-updates lu lr repos source-install si \
            modifyrepo mr",
        valued: "",
    },
    Manager {
        names: "brew",
        subcommands: "install uninstall remove rm reinstall update upgrade list ls info search tap \
            untap cleanup outdated deps uses leaves doctor config pin unpin link unlink bundle \
            fetch autoremove analytics shellenv commands desc formulae casks missing tap-info \
            update-reset --prefix --cellar --cache --version",
        valued: "",
    },
    Manager {
        names: "port",
        subcommands: "install uninstall selfupdate sync upgrade search info installed outdated deps \
            variants contents activate deactivate clean select",
        valued: "",
    },
    Manager {
        names: "choco",
        subcommands: "install uninstall upgrade list search find info outdated pin source config \
            feature apikey pack push export",
        valued: "",
    },
    Manager {
        names: "scoop",
        subcommands: "install uninstall update list search info bucket cache cleanup status hold \
            unhold reset checkup config depends export import prefix which cat download",
        valued: "",
    },
    Manager {
        names: "winget",
        subcommands: "install add uninstall remove rm upgrade update list ls search find show view \
            source export import hash validate features pin download repair",
        valued: "",
    },
    Manager {
        names: "snap",
        subcommands: "install remove refresh revert list info find connect disconnect enable \
            disable set get services start stop restart logs changes version known ack",
        valued: "",
    },
    Manager {
        names: "asdf",
        subcommands: "plugin plugin-add plugin-list install uninstall current global local set \
            list latest reshim where which update info version",
        valued: "",
    },
    Manager {
        names: "mise rtx",
        subcommands: "install i use u uninstall ls list ls-remote current where which latest \
            plugins p settings set unset trust upgrade up prune reshim doctor version self-update \
            cache config cfg env activate sync outdated alias deactivate tool registry link unuse \
            completion",
        valued: "",
    },
    Manager {
        names: "rbenv pyenv nodenv goenv",
        subcommands: "install uninstall global local shell version versions rehash which whence \
            prefix root init update latest",
        valued: "",
    },
    Manager {
        names: "tfenv",
        subcommands: "install use uninstall list list-remote version-name init pin min-required",
        valued: "",
    },
    Manager {
        names: "sdk",
        subcommands: "install i uninstall rm list ls use u default d current c upgrade ug version \
            v help offline selfupdate update flush env home h config",
        valued: "",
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
        names: "helm",
        subcommands: "install upgrade uninstall delete list ls template lint package repo \
            dependency dep pull fetch push show inspect status history rollback get search \
            version env registry test create verify",
        valued: "",
    },
    Manager {
        names: "kubectl",
        subcommands: "apply get describe create delete logs rollout scale config version \
            cluster-info top label annotate patch replace set wait diff explain api-resources \
            api-versions",
        valued: "",
    },
    Manager {
        names: "gh",
        subcommands: "pr issue repo release run workflow api auth gist label secret variable \
            search cache ruleset project org status attestation config completion gpg-key ssh-key \
            version help alias",
        valued: "-R --repo",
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
    Manager {
        names: "tlmgr",
        subcommands: "install update remove info search option paper platform backup restore path \
            repository candidates check conf dump-tlpdb generate init-usertree key list pinning \
            print-platform",
        valued: "",
    },
];

/// Build tools, whose words are targets in files cigen hashes, and pacman, whose are packages.
const TARGETS: &str = "make gmake cmake ninja just task rake gradle gradlew mvn mvnw bazel \
    bazelisk mix rebar3 pacman";

/// Subcommands that run a program named after them.
const RUNNING: &[&str] = &["exec", "run", "x", "dlx"];

/// `cmake -E`'s commands that run nothing and write nothing outside their arguments' own paths.
const CMAKE_E: &str = "echo echo_append make_directory remove remove_directory rm true false \
    sleep capabilities md5sum sha1sum sha256sum sha512sum compare_files environment cat";

/// apt's `-o` settings that run nothing: retries, assumed answers, and dpkg's `--force-` options.
const APT_SETTINGS: &[&str] = &[
    "Acquire::",
    "APT::Get::",
    "APT::Install-Recommends",
    "APT::Install-Suggests",
    "Dpkg::Use-Pty",
    "Dpkg::Options::=--force-",
    "Dpkg::Options::=\"--force-",
];

/// Why an option that runs a program is refused.
const RUNS: &str = "a package manager's or build tool's option that runs a program";

fn listed(list: &str, name: &str) -> bool {
    list.split_whitespace().any(|item| item == name)
}

/// An option, a toolchain (`cargo +nightly`) or a version (`bundle _2.5.0_`).
fn is_option(text: &str) -> bool {
    text.starts_with(['-', '+']) || (text.len() > 2 && text.starts_with('_') && text.ends_with('_'))
}

/// Whether the long option `text` (`--name` or `--name=value`) is `option`, or a prefix of it.
fn names(text: &str, option: &str) -> bool {
    let name = text.split_once('=').map_or(text, |(name, _)| name);
    name.len() > 2 && name.starts_with("--") && option.starts_with(name)
}

/// What `program` with `args` does, or a refusal when an option runs a program.
pub(super) fn read<'a>(program: &str, args: &'a [Word], at: usize) -> Result<Read<'a>, Refusal> {
    refuse(program, args, at)?;
    let runs = args
        .iter()
        .any(|word| RUNNING.contains(&word.text.as_str()));
    if listed(TARGETS, program) {
        return Ok(if runs { Read::Wraps } else { Read::Trusted });
    }
    let Some(manager) = MANAGERS
        .iter()
        .find(|manager| listed(manager.names, program))
    else {
        return Ok(Read::Other);
    };
    let Some(index) = subcommand(args, manager.valued) else {
        return Ok(Read::Wraps);
    };
    let word = args[index].text.as_str();
    if program == "corepack" && matches!(word, "npm" | "pnpm" | "yarn") {
        return read(word, &args[index + 1..], at);
    }
    if program == "bun" && word == "exec" {
        return Ok(args
            .get(index + 1)
            .map_or(Read::Wraps, |script| Read::Text(&script.text)));
    }
    Ok(if !runs && listed(manager.subcommands, word) {
        Read::Trusted
    } else {
        Read::Wraps
    })
}

/// The index of the first word of `args` that isn't an option or the value of one on `valued`.
fn subcommand(args: &[Word], valued: &str) -> Option<usize> {
    let mut index = 0;
    while let Some(text) = args.get(index).map(|word| word.text.as_str()) {
        if text == "--" {
            return None;
        }
        if !is_option(text) {
            return Some(index);
        }
        index += if listed(valued, text) { 2 } else { 1 };
    }
    None
}

/// Refuses an option of `program` that runs a program.
fn refuse(program: &str, args: &[Word], at: usize) -> Result<(), Refusal> {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    let any = |test: &dyn Fn(&str) -> bool| texts.iter().any(|text| test(text));
    let refused = match program {
        "cmake" => {
            let commands = texts.windows(2).filter(|pair| pair[0] == "-E");
            let mut commands = commands.map(|pair| pair[1]);
            if commands.any(|command| !listed(CMAKE_E, command)) || texts.last() == Some(&"-E") {
                return Err(("a `cmake -E` command cigen doesn't read", at));
            }
            false
        }
        "go" => any(&|text| {
            let name = text.trim_start_matches('-');
            let name = name.split_once('=').map_or(name, |(name, _)| name);
            text.starts_with('-') && matches!(name, "exec" | "toolexec" | "vettool")
        }),
        "cargo" => any(&|text| names(text, "--config")),
        "gh" => {
            texts.iter().find(|text| !is_option(text)) == Some(&"alias")
                && any(&|text| text == "-s" || names(text, "--shell"))
        }
        "mvn" | "mvnw" => {
            any(&|text| text.starts_with("exec:") || text.contains("exec-maven-plugin"))
        }
        "apt-get" | "apt" | "aptitude" => apt(&texts),
        "npm" | "pnpm" | "yarn" | "bun" => any(&|text| {
            text.starts_with('-') && (text.contains("shell") || text.contains("node-options"))
        }),
        "helm" => any(&|text| names(text, "--post-renderer")),
        "pacman" => any(&|text| names(text, "--hookdir") || names(text, "--config")),
        _ => false,
    };
    if refused {
        return Err((RUNS, at));
    }
    Ok(())
}

/// Whether apt's options run a program: `-c` (a configuration file) or an `-o` setting not on
/// [`APT_SETTINGS`].
fn apt(texts: &[&str]) -> bool {
    let mut index = 0;
    while let Some(text) = texts.get(index).copied() {
        index += 1;
        let setting = match text {
            "-o" | "--option" => {
                index += 1;
                texts.get(index - 1).copied().unwrap_or("")
            }
            _ if text.starts_with("--option=") => &text["--option=".len()..],
            _ if text.starts_with("-o") => &text[2..],
            _ if text.starts_with("-c") || names(text, "--config-file") => return true,
            _ => continue,
        };
        if !APT_SETTINGS.iter().any(|safe| setting.starts_with(safe)) {
            return true;
        }
    }
    false
}
