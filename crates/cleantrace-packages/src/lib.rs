//! Package-manager adapters. Discovery and removal use separate command paths.
mod local;
mod native;
mod query;
mod sandbox;

use anyhow::{Result, ensure};
use cleantrace_core::{Inventory, Method};
use serde::Serialize;
use std::{path::Path, process::Stdio};
use tokio::process::Command;

#[derive(Default, Debug)]
pub struct Discovery {
    pub inventory: Inventory,
    pub orphans: Vec<Package>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Package {
    name: String,
    method: Method,
}

impl Package {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn method(&self) -> Method {
        self.method
    }

    fn from_query(name: &str, method: Method) -> Option<Self> {
        let valid = !name.is_empty()
            && name.len() < 200
            && name.as_bytes()[0].is_ascii_alphanumeric()
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"+.-_:".contains(&c))
            && !name.ends_with(['+', '-'])
            && !name.contains("..")
            && ![
                "linux-image",
                "linux-headers",
                "kernel",
                "systemd",
                "grub",
                "shim-",
                "libc6",
                "pacman",
                "glibc",
                "linux-firmware",
            ]
            .iter()
            .any(|prefix| name.starts_with(prefix));
        valid.then(|| Self {
            name: name.into(),
            method,
        })
    }

    /// Re-query orphan status and require the simulated transaction to match
    /// exactly one user-confirmed target. No recursive/force option is used.
    pub async fn remove_confirmed(&self) -> Result<()> {
        ensure!(!rustix::process::geteuid().is_root(), "refusing root GUI");
        let current = match self.method {
            Method::Apt => native::apt().await,
            Method::Pacman => native::pacman().await,
            Method::Rpm => native::rpm().await,
            _ => anyhow::bail!("unsupported package manager"),
        };
        ensure!(current.orphans.contains(self), "package no longer unneeded");
        let name = self.name.as_str();
        let args = match self.method {
            Method::Apt => {
                let sim = query::run("apt-get", &["-s", "remove", "--", name]).await?;
                ensure!(
                    native::single_removal(&sim, name),
                    "APT dependency check failed"
                );
                // dpkg refuses broken dependencies and cannot add extra removal targets.
                vec!["/usr/bin/dpkg", "--remove", "--", name]
            }
            Method::Pacman => {
                let sim = query::run(
                    "pacman",
                    &["-R", "--print", "--print-format", "%n", "--", name],
                )
                .await?;
                ensure!(sim.trim() == name, "Pacman dependency check failed");
                vec![
                    "/usr/bin/pacman",
                    "-R",
                    "--unneeded",
                    "--noconfirm",
                    "--",
                    name,
                ]
            }
            Method::Rpm => {
                query::run("rpm", &["-e", "--test", "--", name]).await?;
                vec!["/usr/bin/rpm", "-e", "--", name]
            }
            _ => unreachable!(),
        };
        let output = Command::new("/usr/bin/pkexec")
            .args(args)
            .stdin(Stdio::null())
            .current_dir("/")
            .output()
            .await?;
        ensure!(
            output.status.success(),
            "{}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
        Ok(())
    }
}

pub async fn discover(home: &Path) -> Discovery {
    let own = home.to_owned();
    let (apt, pacman, rpm, flatpak, snap, local) = tokio::join!(
        native::apt(),
        native::pacman(),
        native::rpm(),
        sandbox::flatpak(),
        sandbox::snap(),
        tokio::task::spawn_blocking(move || local::discover(&own))
    );
    let mut result = Discovery::default();
    for backend in [flatpak, snap, pacman, apt, rpm] {
        result.inventory.merge(backend.inventory);
        result.orphans.extend(backend.orphans);
    }
    match local {
        Ok(inv) => result.inventory.merge(inv),
        Err(e) => result.inventory.warnings.push(e.to_string()),
    }
    result.orphans.sort_by(|a, b| a.name.cmp(&b.name));
    result.orphans.dedup();
    result
}
