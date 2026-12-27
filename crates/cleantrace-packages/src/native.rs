use crate::{
    Discovery, Package,
    query::{available, run},
};
use cleantrace_core::{Inventory, Method, fs};
use std::{
    collections::HashSet,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

// Aliases are for finding application data only. Package operations require
// the literal name returned by the same manager's installed-package query.
fn add_orphans<'a>(
    result: &mut Discovery,
    method: Method,
    installed: &HashSet<String>,
    names: impl Iterator<Item = &'a str>,
) {
    for name in names {
        let base = if method == Method::Apt {
            name.split(':').next().unwrap()
        } else {
            name
        };
        if installed.contains(base)
            && let Some(pkg) = Package::from_query(name, method)
        {
            result.orphans.push(pkg);
        }
    }
}

fn log_removals(inventory: &mut Inventory, method: Method) {
    let Ok(parent) = fs::directory(Path::new("/var/log")) else {
        return;
    };
    let log = if method == Method::Apt {
        "dpkg.log"
    } else {
        "pacman.log"
    };
    let Ok(mut file) = fs::file(&parent, Path::new(log)) else {
        return;
    };
    let length = file.metadata().map_or(0, |m| m.len());
    if file
        .seek(SeekFrom::Start(length.saturating_sub(1024 * 1024)))
        .is_err()
    {
        return;
    }
    let mut text = String::new();
    if file.take(1024 * 1024).read_to_string(&mut text).is_err() {
        return;
    }
    for line in text.lines() {
        let fields: Vec<_> = line.split_whitespace().take(4).collect();
        if let [_, _, "remove" | "purge", pkg] | [_, "[ALPM]", "removed", pkg] = fields.as_slice() {
            inventory.uninstall(pkg.split(':').next().unwrap(), method);
        }
    }
}

fn parse_dpkg(inv: &mut Inventory, rows: &str) -> HashSet<String> {
    let mut installed = HashSet::new();
    for line in rows.lines() {
        if let Some((status, name)) = line.split_once('\t') {
            match status.as_bytes().get(1) {
                Some(b'i') => {
                    inv.register(name, Method::Apt);
                    installed.insert(name.to_owned());
                }
                Some(b'U' | b'F' | b'H' | b'W' | b't') => inv.register(name, Method::Apt),
                Some(b'c') => inv.uninstall(name, Method::Apt),
                _ => (),
            }
        }
    }
    installed
}

fn apt_targets(sim: &str) -> impl Iterator<Item = &str> {
    sim.lines()
        .filter_map(|l| l.strip_prefix("Remv ")?.split_whitespace().next())
}

pub(super) fn single_removal(sim: &str, name: &str) -> bool {
    !sim.lines()
        .any(|l| l.starts_with("Inst ") || l.starts_with("Conf ") || l.starts_with("Purg "))
        && apt_targets(sim).eq([name])
}

pub async fn apt() -> Discovery {
    let mut d = Discovery::default();
    if !available("dpkg-query") {
        return d;
    }
    let installed = match run(
        "dpkg-query",
        &["-W", "-f=${db:Status-Abbrev}\t${Package}\n"],
    )
    .await
    {
        Ok(rows) => {
            let installed = parse_dpkg(&mut d.inventory, &rows);
            log_removals(&mut d.inventory, Method::Apt);
            d.inventory.finish(Method::Apt);
            installed
        }
        Err(e) => {
            d.inventory.warnings.push(format!("DPKG: {e:#}"));
            return d;
        }
    };
    if available("apt-get") {
        match run("apt-get", &["-s", "autoremove"]).await {
            Ok(sim) => add_orphans(&mut d, Method::Apt, &installed, apt_targets(&sim)),
            Err(e) => d.inventory.warnings.push(format!("APT: {e:#}")),
        }
    }
    d
}

pub async fn pacman() -> Discovery {
    let mut d = Discovery::default();
    if !available("pacman") {
        return d;
    }
    let (all, foreign, orphans) = tokio::join!(
        run("pacman", &["-Qq"]),
        run("pacman", &["-Qmq"]),
        run("pacman", &["-Qdtq"])
    );
    if let Ok(rows) = foreign {
        for name in rows.lines() {
            d.inventory.register(name, Method::Foreign);
        }
    }
    let mut installed = HashSet::new();
    match all {
        Ok(rows) => {
            for name in rows.lines() {
                d.inventory.register(name, Method::Pacman);
                installed.insert(name.to_owned());
            }
            log_removals(&mut d.inventory, Method::Pacman);
            d.inventory.finish(Method::Pacman);
        }
        Err(e) => d.inventory.warnings.push(format!("Pacman: {e:#}")),
    }
    match orphans {
        Ok(names) => add_orphans(&mut d, Method::Pacman, &installed, names.lines()),
        Err(e) => d.inventory.warnings.push(format!("Pacman: {e:#}")),
    }
    d
}

pub async fn rpm() -> Discovery {
    let mut d = Discovery::default();
    if !available("rpm") {
        return d;
    }
    let mut installed = HashSet::new();
    match run("rpm", &["-qa", "--qf", "%{NAME}\\n"]).await {
        Ok(rows) => {
            for name in rows.lines() {
                d.inventory.register(name, Method::Rpm);
                installed.insert(name.to_owned());
            }
            d.inventory.finish(Method::Rpm);
        }
        Err(e) => {
            d.inventory.warnings.push(format!("RPM: {e:#}"));
            return d;
        }
    }
    if let Some(tool) = ["dnf5", "dnf"].into_iter().find(|t| available(t)) {
        match run(
            tool,
            &[
                "--cacheonly",
                "--quiet",
                "repoquery",
                "--unneeded",
                "--qf",
                "%{name}",
            ],
        )
        .await
        {
            Ok(names) => add_orphans(&mut d, Method::Rpm, &installed, names.lines()),
            Err(e) => d.inventory.warnings.push(format!("DNF: {e:#}")),
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_targets_never_use_display_aliases_or_partial_matches() {
        for manager in [Method::Pacman, Method::Rpm, Method::Apt] {
            let mut result = Discovery::default();
            result.inventory.register("spotify-client", manager);
            let installed = HashSet::from(["spotify-client".into()]);
            let output = "spotify\nspotify-client extra\ncom.spotify.Client\nspotify-client\n";
            add_orphans(&mut result, manager, &installed, output.lines());
            assert_eq!(result.orphans.len(), 1);
            assert_eq!(result.orphans[0].name(), "spotify-client");
        }
    }
    #[test]
    fn dpkg_residual_state_and_installed_app_are_distinct() {
        let mut inv = Inventory::default();
        parse_dpkg(&mut inv, "ii \tvlc\nrc \told-editor\nii \tspotify-client\n");
        inv.finish(Method::Apt);
        assert_eq!(inv.installed("org.videolan.VLC"), Some(Method::Apt));
        assert_eq!(inv.installed("com.spotify.Client"), Some(Method::Apt));
        assert_eq!(inv.installed("old-editor"), None);
        assert_eq!(inv.removed("OldEditor"), Some(Method::Apt));
    }

    #[test]
    fn extra_transaction_targets_fail_closed() {
        assert!(single_removal("Remv editor [3]", "editor"));
        assert!(!single_removal("Remv editor [3]\nRemv libc6 [2]", "editor"));
        assert!(!single_removal("Remv editor [3]\nInst other", "editor"));
        assert!(!single_removal("", "editor"));
        for invalid in [
            "",
            "--help",
            "file/target",
            "$(date)",
            "x;y",
            "libc6",
            "kernel-core",
            "pkg*",
        ] {
            assert!(Package::from_query(invalid, Method::Apt).is_none());
        }
    }

    #[tokio::test]
    #[ignore = "read-only smoke test of this host's package managers"]
    async fn host_inventory() {
        let home = tempfile::tempdir().unwrap();
        let data = crate::discover(home.path()).await;
        eprintln!(
            "{} orphan candidates; warnings: {:?}",
            data.orphans.len(),
            data.inventory.warnings
        );
        if available("dpkg-query") {
            assert!(data.inventory.complete(Method::Apt));
            assert_eq!(data.inventory.installed("dpkg"), Some(Method::Apt));
            assert!(
                !data
                    .inventory
                    .warnings
                    .iter()
                    .any(|s| s.starts_with("APT:"))
            );
        }
    }
}
