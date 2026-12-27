use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub enum Method {
    Pacman,
    Foreign,
    Apt,
    Rpm,
    Flatpak,
    Snap,
    AppImage,
    Desktop,
    Path,
    Manual,
    Unknown,
}

impl Method {
    pub fn label(self, de: bool) -> &'static str {
        match self {
            Self::Pacman => "Pacman",
            Self::Foreign => {
                if de {
                    "Pacman · Fremdpaket / AUR"
                } else {
                    "Pacman · foreign / AUR"
                }
            }
            Self::Apt => "APT / DPKG",
            Self::Rpm => "RPM / DNF",
            Self::Flatpak => "Flatpak",
            Self::Snap => "Snap",
            Self::AppImage => "AppImage",
            Self::Desktop => {
                if de {
                    "Desktop-Eintrag"
                } else {
                    "Desktop file"
                }
            }
            Self::Path => "PATH",
            Self::Manual => {
                if de {
                    "Manuell"
                } else {
                    "Manual"
                }
            }
            Self::Unknown => {
                if de {
                    "Unbekannt"
                } else {
                    "Unknown"
                }
            }
        }
    }
}

// An exact alias is stronger evidence than sharing a vendor or a substring.
const ALIASES: &[(&str, &[&str])] = &[
    (
        "Visual Studio Code",
        &[
            "code",
            "vscode",
            "codeoss",
            "visualstudiocodebin",
            "comvisualstudiocode",
        ],
    ),
    ("VSCodium", &["codium", "vscodiumbin", "comvscodiumcodium"]),
    (
        "Firefox",
        &[
            "firefoxesr",
            "orgmozillafirefox",
            "mozillafirefox",
            "firefoxbin",
            "mozilla",
        ],
    ),
    (
        "Thunderbird",
        &["orgmozillathunderbird", "mozillathunderbird"],
    ),
    (
        "Google Chrome",
        &["chrome", "googlechromestable", "comgooglechrome"],
    ),
    ("Chromium", &["chromiumbrowser", "orgchromiumchromium"]),
    (
        "Brave",
        &["bravebrowser", "bravesoftware", "combravebrowser"],
    ),
    (
        "Spotify",
        &["spotifyclient", "comspotifyclient", "spotifylauncher"],
    ),
    (
        "Discord",
        &["comdiscordappdiscord", "discordcanary", "discordptb"],
    ),
    ("Slack", &["slackdesktop", "comslackslack"]),
    (
        "Telegram",
        &["telegramdesktop", "orgtelegramdesktop", "tdata"],
    ),
    ("Signal", &["signaldesktop", "orgsignalsignal"]),
    (
        "Steam",
        &[
            "steaminstaller",
            "steamlauncher",
            "comvalvesoftwaresteam",
            "steamnative",
        ],
    ),
    ("VLC", &["orgvideolanvlc", "vlcbin", "videolan"]),
    ("OBS Studio", &["obs", "comobsprojectstudio"]),
    ("GIMP", &["orggimpgimp", "gimp30"]),
    ("Blender", &["orgblenderblender", "blenderfoundation"]),
    ("Inkscape", &["orginkscapeinkscape"]),
    ("Obsidian", &["mdobsidianobsidian", "obsidianappimage"]),
    (
        "LibreOffice",
        &["orglibreofficelibreoffice", "libreofficecore", "soffice"],
    ),
    ("Postman", &["comgetpostmanpostman", "postmanbin"]),
    ("Zoom", &["zoomus", "uszoomzoom"]),
    ("Krita", &["orgkdekrita"]),
    ("Kdenlive", &["orgkdekdenlive"]),
    ("KeePassXC", &["orgkeepassxckeepassxc"]),
    ("Bitwarden", &["combitwardendesktop", "bitwardendesktop"]),
    (
        "JetBrains",
        &[
            "jetbrainstoolbox",
            "jetbrainsidea",
            "intellijidea",
            "pycharm",
        ],
    ),
    (
        "Microsoft Edge",
        &["microsoftedgestable", "commicrosoftedge", "msedge"],
    ),
    ("Element", &["elementdesktop", "imriotriot"]),
];

pub(crate) fn key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn catalog() -> &'static HashMap<String, &'static str> {
    static DATA: std::sync::OnceLock<HashMap<String, &str>> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        let mut map = HashMap::new();
        for &(app, aliases) in ALIASES {
            map.insert(key(app), app);
            for &alias in aliases {
                map.insert(alias.to_owned(), app);
            }
        }
        map
    })
}

pub fn identity(name: &str) -> Option<&'static str> {
    catalog().get(&key(name)).copied()
}

fn canonical(name: &str) -> String {
    let normalized = key(name);
    catalog()
        .get(&normalized)
        .map(|app| key(app))
        .unwrap_or(normalized)
}

#[derive(Default, Debug)]
pub struct Inventory {
    installed: HashMap<String, Method>,
    removed: HashMap<String, Method>,
    icons: HashMap<String, String>,
    complete: HashSet<Method>,
    pub warnings: Vec<String>,
}

impl Inventory {
    pub fn register(&mut self, name: &str, method: Method) {
        let id = canonical(name);
        if id.is_empty() {
            return;
        }
        self.installed.entry(id).or_insert(method);
        if name.matches('.').count() >= 2
            && let Some(last) = name.rsplit('.').next()
            && last.len() >= 4
        {
            self.installed.entry(canonical(last)).or_insert(method);
        }
        for suffix in ["-bin", "-git", "-stable", "-desktop", "-nightly", "-beta"] {
            if let Some(base) = name.strip_suffix(suffix) {
                self.installed.entry(canonical(base)).or_insert(method);
            }
        }
    }
    pub fn uninstall(&mut self, name: &str, method: Method) {
        self.removed.insert(canonical(name), method);
    }
    pub fn add_icon(&mut self, name: &str, icon: &str) {
        if !icon.is_empty() && icon.len() <= 200 && !icon.contains('/') {
            self.icons.insert(canonical(name), icon.to_owned());
        }
    }
    pub fn icon(&self, name: &str) -> Option<&str> {
        self.icons.get(&canonical(name)).map(String::as_str)
    }
    pub fn finish(&mut self, method: Method) {
        self.complete.insert(method);
    }
    pub fn complete(&self, method: Method) -> bool {
        self.complete.contains(&method)
    }
    pub fn installed(&self, name: &str) -> Option<Method> {
        self.installed.get(&canonical(name)).copied().or_else(|| {
            let last = name.trim_start_matches('.').rsplit('.').next()?;
            (last.len() >= 4)
                .then(|| self.installed.get(&canonical(last)).copied())
                .flatten()
        })
    }
    pub fn removed(&self, name: &str) -> Option<Method> {
        self.removed
            .get(&canonical(name))
            .copied()
            .filter(|m| self.complete(*m))
    }
    pub fn merge(&mut self, other: Self) {
        for (k, v) in other.installed {
            self.installed.entry(k).or_insert(v);
        }
        self.icons.extend(other.icons);
        self.removed.extend(other.removed);
        self.complete.extend(other.complete);
        self.warnings.extend(other.warnings);
    }
}
