//! Read-only application inventory, classification and filesystem inspection.
pub mod fs;
mod inventory;
mod rules;
mod scan;

pub use inventory::{Inventory, Method, identity};
pub use rules::{Category, Explanation, Verdict};
pub use scan::{Finding, Progress, Report, Safety, Snapshot, inspect, scan};

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Location {
    Config,
    Cache,
    Data,
    State,
    Bin,
    Flatpak,
    Snap,
    Hidden,
}

impl Location {
    pub const ALL: [Self; 8] = [
        Self::Config,
        Self::Cache,
        Self::Data,
        Self::State,
        Self::Bin,
        Self::Flatpak,
        Self::Snap,
        Self::Hidden,
    ];

    pub fn directory(self) -> &'static str {
        match self {
            Self::Config => ".config",
            Self::Cache => ".cache",
            Self::Data => ".local/share",
            Self::State => ".local/state",
            Self::Bin => ".local/bin",
            Self::Flatpak => ".var/app",
            Self::Snap => "snap",
            Self::Hidden => "",
        }
    }

    pub fn accepts(self, name: &str) -> bool {
        !name.is_empty()
            && !matches!(name, "." | "..")
            && !name.contains('/')
            && !name.contains(char::is_control)
            && !name.contains([
                '\u{202e}', '\u{202d}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
            ])
            && (self != Self::Hidden
                || (name.starts_with('.')
                    && !matches!(name, ".cache" | ".config" | ".local" | ".var")))
    }

    /// Only immediate children of an approved root can ever be moved.
    pub fn resolve<'a>(home: &Path, path: &'a Path) -> Option<(Self, &'a str)> {
        let name = path.file_name()?.to_str()?;
        Self::ALL
            .into_iter()
            .find(|loc| {
                loc.accepts(name)
                    && home.join(loc.directory()).join(name).as_os_str() == path.as_os_str()
            })
            .map(|loc| (loc, name))
    }
}

pub fn excluded(paths: &std::collections::BTreeSet<PathBuf>, path: &Path) -> bool {
    paths
        .iter()
        .any(|entry| path.starts_with(entry) || entry.starts_with(path))
}

pub fn protected(location: Location, name: &str) -> bool {
    rules::protected(location, name)
}
