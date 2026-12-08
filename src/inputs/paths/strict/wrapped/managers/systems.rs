//! System package managers, version managers and command-line clients: apt, brew, mise, gh and
//! their kin.

use super::Manager;

pub(super) const MANAGERS: &[Manager] = &[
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
        names: "tlmgr",
        subcommands: "install update remove info search option paper platform backup restore path \
            repository candidates check conf dump-tlpdb generate init-usertree key list pinning \
            print-platform",
        valued: "",
    },
];
