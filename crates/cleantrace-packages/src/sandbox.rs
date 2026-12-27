use crate::{
    Discovery,
    query::{available, run},
};
use cleantrace_core::Method;

pub async fn flatpak() -> Discovery {
    let mut d = Discovery::default();
    if !available("flatpak") {
        return d;
    }
    match run("flatpak", &["list", "--app", "--columns=application,name"]).await {
        Ok(rows) => {
            for line in rows.lines() {
                for name in line.split('\t') {
                    d.inventory.register(name, Method::Flatpak);
                }
            }
            d.inventory.finish(Method::Flatpak);
            // Some systems do not retain a journal readable by the current user.
            if let Ok(history) = run("flatpak", &["history", "--columns=change,ref:full"]).await {
                for line in history.lines() {
                    if let Some((change, reference)) = line.split_once('\t')
                        && change.eq_ignore_ascii_case("uninstall")
                        && let Some(id) = reference
                            .strip_prefix("app/")
                            .and_then(|s| s.split('/').next())
                    {
                        d.inventory.uninstall(id, Method::Flatpak);
                    }
                }
            }
        }
        Err(e) => d.inventory.warnings.push(format!("Flatpak: {e:#}")),
    }
    d
}

#[derive(serde::Deserialize)]
struct Sequence {
    current: String,
}

fn snap_sequences() -> Option<Discovery> {
    use cleantrace_core::fs;
    use std::{io::Read, path::Path};
    let root = fs::directory(Path::new("/var/lib/snapd/sequence")).ok()?;
    let mut discovery = Discovery::default();
    for entry in fs::entries(&root).ok()? {
        let entry = entry.ok()?;
        let name = fs::name(&entry).to_str()?;
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        let file = fs::file(&root, Path::new(name)).ok()?;
        let data: Sequence = serde_json::from_reader(file.take(1024 * 1024)).ok()?;
        if !matches!(data.current.as_str(), "" | "0" | "unset") {
            discovery.inventory.register(id, Method::Snap);
        }
    }
    discovery.inventory.finish(Method::Snap);
    Some(discovery)
}

pub async fn snap() -> Discovery {
    if let Some(installed) = snap_sequences() {
        return installed;
    }
    let mut d = Discovery::default();
    if !available("snap") {
        return d;
    }
    match run("snap", &["list"]).await {
        Ok(rows) => {
            for name in rows
                .lines()
                .skip(1)
                .filter_map(|l| l.split_whitespace().next())
            {
                d.inventory.register(name, Method::Snap);
            }
            d.inventory.finish(Method::Snap);
        }
        Err(e) => d.inventory.warnings.push(format!("Snap: {e:#}")),
    }
    d
}
