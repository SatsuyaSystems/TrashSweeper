use crate::{Inventory, Location, Method, identity, inventory::key};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Category {
    Orphan,
    Possible,
    Installed,
    Protected,
    Unknown,
}

impl Category {
    pub fn label(self, de: bool) -> &'static str {
        match (self, de) {
            (Self::Orphan, true) => "Verwaist",
            (Self::Orphan, false) => "Orphaned",
            (Self::Possible, true) => "Möglicherweise verwaist",
            (Self::Possible, false) => "Possibly orphaned",
            (Self::Installed, true) => "Installiert",
            (Self::Installed, false) => "Installed",
            (Self::Protected, true) => "Geschützt",
            (Self::Protected, false) => "Protected",
            (Self::Unknown, true) => "Unbekannt",
            (Self::Unknown, false) => "Unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Explanation {
    Sensitive,
    Unsafe,
    Executable,
    Present,
    Removal,
    Sandbox,
    OldProfile,
    NoEvidence,
}

impl Explanation {
    pub fn text(self, de: bool) -> &'static str {
        let (german, english) = match self {
            Self::Sensitive => (
                "Persönliche Daten, Zugangsdaten oder eine Systemkomponente. Entfernung gesperrt.",
                "Personal data, credentials or a system component. Removal is blocked.",
            ),
            Self::Unsafe => (
                "Unvollständiger Zugriff, sensible Inhalte, fremder Besitzer oder spezielle Datei. Entfernung gesperrt.",
                "Incomplete access, sensitive content, a different owner or special files. Removal is blocked.",
            ),
            Self::Executable => (
                "Lokales Programm oder Skript. Dieser Pfad bleibt geschützt.",
                "Local program or script. This path is protected.",
            ),
            Self::Present => (
                "Ein Paket, Programm oder Desktop-Eintrag passt zu dieser Anwendung.",
                "A package, program or desktop entry matches this application.",
            ),
            Self::Removal => (
                "Die Paketdatenbank oder das Protokoll bestätigt eine Entfernung. Kein passendes Programm gefunden.",
                "The package database or log records a removal. No matching program was found.",
            ),
            Self::Sandbox => (
                "App-spezifischer Sandbox-Ordner ohne Eintrag im zugehörigen Paketmanager. Nutzerdaten sind möglich.",
                "App-specific sandbox without a matching package manager entry. It may contain user data.",
            ),
            Self::OldProfile => (
                "Bekannter App-Name und seit mindestens 90 Tagen unverändert. Eine Deinstallation ist nicht belegt.",
                "Recognized app name and no changes for at least 90 days. An uninstall is unconfirmed.",
            ),
            Self::NoEvidence => (
                "Zu wenige Hinweise für eine eindeutige Zuordnung. Ein fehlender Paketname reicht nicht aus.",
                "Insufficient evidence for a reliable match. A missing package name alone is inconclusive.",
            ),
        };
        if de { german } else { english }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub category: Category,
    /// Confidence in this classification, not the probability that data is disposable.
    pub confidence: u8,
    pub reason: Explanation,
    pub method: Method,
}

pub(crate) fn protected(location: Location, name: &str) -> bool {
    let n = key(name);
    location == Location::Bin
        || n.is_empty()
        || matches!(
            n.as_str(),
            "ssh"
                | "gnupg"
                | "gpg"
                | "pki"
                | "ssl"
                | "passwordstore"
                | "secrets"
                | "keepassxc"
                | "wallet"
                | "kwalletd"
                | "aws"
                | "azure"
                | "kube"
                | "docker"
                | "containers"
                | "git"
                | "gitconfig"
                | "gitcredentials"
                | "netrc"
                | "npmrc"
                | "bashrc"
                | "bashhistory"
                | "profile"
                | "zshrc"
                | "zshhistory"
                | "config"
                | "cache"
                | "local"
                | "var"
                | "snap"
                | "localshare"
                | "systemd"
                | "dbus"
                | "dconf"
                | "gnome"
                | "gnomeshell"
                | "kde"
                | "plasma"
                | "pulse"
                | "pipewire"
                | "wireplumber"
                | "gvfs"
                | "xdg"
                | "autostart"
                | "applications"
                | "icons"
                | "themes"
                | "fonts"
                | "mime"
                | "desktop"
                | "documents"
                | "pictures"
                | "music"
                | "videos"
                | "downloads"
                | "public"
                | "templates"
                | "backups"
                | "mail"
                | "evolution"
                | "calendar"
                | "contacts"
                | "flatpak"
                | "trash"
                | "trashsweeper"
                | "cleantrace"
                | "codex"
                | "agents"
                | "cargo"
                | "rustup"
                | "wine"
                | "gradle"
                | "nvm"
                | "android"
                | "onedrive"
                | "dropbox"
                | "nextcloud"
                | "keyrings"
                | "tor"
                | "certificates"
                | "virtualbox"
                | "libvirt"
                | "lxc"
                | "gnomekeyring"
                | "xdgportal"
                | "fontconfig"
                | "xauthority"
                | "iceauthority"
                | "xresources"
                | "xsessions"
                | "userdirsdirs"
                | "nix"
                | "direnv"
                | "vscodeextensions"
                | "bashlogout"
                | "bashprofile"
                | "gcloud"
                | "mozilla"
                | "pass"
                | "syncthing"
        )
        || [
            "gtk",
            "kde",
            "kwallet",
            "keyring",
            "1password",
            "bitwarden",
            "orgfreedesktop",
            "orggnomekeyring",
            "idrs",
            "ided25519",
            "credentials",
            "password",
            "secret",
            "token",
            "privatekey",
            "sshconfig",
            "keepass",
            "wallet",
            "gnupg",
        ]
        .iter()
        .any(|prefix| n.starts_with(prefix))
        || (location != Location::Cache
            && matches!(
                identity(name),
                Some(
                    "Firefox"
                        | "Thunderbird"
                        | "Google Chrome"
                        | "Chromium"
                        | "Brave"
                        | "Microsoft Edge"
                        | "Steam"
                        | "Signal"
                        | "Telegram"
                        | "KeePassXC"
                        | "Bitwarden"
                )
            ))
}

pub(crate) fn classify(
    location: Location,
    name: &str,
    old: bool,
    unsafe_tree: bool,
    inv: &Inventory,
) -> Verdict {
    use Category::*;
    use Explanation::*;
    let guess = match location {
        Location::Flatpak => Method::Flatpak,
        Location::Snap => Method::Snap,
        Location::Bin => Method::Manual,
        _ => Method::Unknown,
    };
    let installed = inv.installed(name);
    // A native uninstall says nothing about a similarly named sandbox.
    let removed = inv
        .removed(name)
        .filter(|m| guess == Method::Unknown || *m == guess);
    let method = installed.or(removed).unwrap_or(guess);
    let (category, confidence, reason) = if location == Location::Bin {
        (Protected, 100, Executable)
    } else if protected(location, name) {
        (Protected, 100, Sensitive)
    } else if unsafe_tree {
        (Protected, 100, Unsafe)
    } else if installed.is_some() {
        (
            Installed,
            if matches!(method, Method::Desktop | Method::Manual) {
                80
            } else {
                98
            },
            Present,
        )
    } else if removed.is_some() && (guess == Method::Unknown || inv.complete(guess)) {
        (Orphan, if old { 98 } else { 91 }, Removal)
    } else if inv.complete(guess)
        && ((location == Location::Flatpak
            && name.split('.').count() >= 3
            && name.split('.').all(|part| {
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
            }))
            || (location == Location::Snap
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')))
    {
        (Possible, if old { 80 } else { 65 }, Sandbox)
    } else if old
        && identity(name).is_some()
        && [
            Method::Apt,
            Method::Pacman,
            Method::Rpm,
            Method::Flatpak,
            Method::Snap,
        ]
        .iter()
        .any(|m| inv.complete(*m))
    {
        (Possible, 55, OldProfile)
    } else {
        (Unknown, 0, NoEvidence)
    };
    Verdict {
        category,
        confidence,
        reason,
        method,
    }
}
