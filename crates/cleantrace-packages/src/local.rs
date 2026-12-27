use cleantrace_core::{Inventory, Method, fs};
use rustix::fs::FileType;
use std::{
    io::Read,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
};

fn desktop(inv: &mut Inventory, dir: &OwnedFd, name: &str) {
    let Some(stem) = name.strip_suffix(".desktop") else {
        return;
    };
    let Ok(file) = fs::file(dir, Path::new(name)) else {
        return;
    };
    let mut contents = String::new();
    if file.take(128 * 1024).read_to_string(&mut contents).is_err() {
        return;
    }
    let mut section = false;
    let mut ids = vec![stem];
    let mut icon = "";
    let mut is_app = false;
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line == "[Desktop Entry]";
        }
        if !section {
            continue;
        }
        if let Some((field, value)) = line.split_once('=') {
            match field {
                "Type" => is_app = value == "Application",
                "Hidden" if value == "true" => return,
                "Name" | "StartupWMClass" | "X-Flatpak" | "X-SnapInstanceName" => ids.push(value),
                "Icon" => icon = value,
                "Exec" | "TryExec" => {
                    // Parse only a basename as an alias. Never execute the desktop entry.
                    if let Some(binary) = value
                        .split_whitespace()
                        .next()
                        .and_then(|s| Path::new(s.trim_matches('"')).file_name()?.to_str())
                        && !matches!(binary, "env" | "flatpak" | "snap" | "sh" | "bash")
                    {
                        ids.push(binary);
                    }
                }
                _ => (),
            }
        }
    }
    if is_app {
        for id in ids {
            inv.register(id, Method::Desktop);
            inv.add_icon(id, icon);
        }
    }
}

fn app_image(inv: &mut Inventory, name: &str) {
    if name.to_ascii_lowercase().ends_with(".appimage") {
        let stem = &name[..name.len() - 9];
        inv.register(stem, Method::AppImage);
        let mut stem = ["-x86_64", "-aarch64", "-amd64"]
            .into_iter()
            .find_map(|suffix| stem.strip_suffix(suffix))
            .unwrap_or(stem);
        if let Some((i, _)) = stem.match_indices(['-', '_']).find(|(i, _)| {
            stem[i + 1..]
                .trim_start_matches('v')
                .starts_with(|c: char| c.is_ascii_digit())
        }) {
            stem = &stem[..i];
        }
        inv.register(stem, Method::AppImage);
    }
}

fn inspect(inv: &mut Inventory, root: &Path, method: Method) {
    let Ok(dir) = fs::directory(root) else { return };
    let Ok(entries) = fs::entries(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(name) = fs::name(&entry).to_str() else {
            continue;
        };
        let Ok(st) = fs::stat(&dir, name.as_ref()) else {
            continue;
        };
        let kind = fs::kind(&st);
        if kind == FileType::Directory && method == Method::Manual {
            inv.register(name, method);
            let folder = root.join(name);
            inspect(inv, &folder.join("bin"), Method::Path);
            inspect(inv, &folder, Method::AppImage);
        }
        if kind != FileType::RegularFile {
            continue;
        }
        match method {
            Method::Desktop => desktop(inv, &dir, name),
            Method::Path | Method::Manual if st.st_mode & 0o111 != 0 => {
                app_image(inv, name);
                inv.register(name, method);
            }
            Method::AppImage => app_image(inv, name),
            _ => (),
        }
    }
}

pub fn discover(home: &Path) -> Inventory {
    let mut inv = Inventory::default();
    for dir in [
        home.join("Applications"),
        home.join("AppImages"),
        home.join("Downloads"),
        home.join(".local/bin"),
        home.to_owned(),
        PathBuf::from("/opt"),
    ] {
        inspect(&mut inv, &dir, Method::AppImage);
    }
    for dir in [
        home.join(".local/opt"),
        home.join("opt"),
        home.join(".local/apps"),
        home.join("bin"),
        PathBuf::from("/opt"),
        PathBuf::from("/usr/local/bin"),
    ] {
        inspect(&mut inv, &dir, Method::Manual);
    }
    for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .chain([home.join(".local/bin")])
        .filter(|p| p.is_absolute())
    {
        inspect(&mut inv, &dir, Method::Path);
    }
    for dir in [
        PathBuf::from("/usr/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/var/lib/snapd/desktop/applications"),
        home.join(".local/share/applications"),
    ] {
        inspect(&mut inv, &dir, Method::Desktop);
    }
    inv
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn local_backends_index_names_but_do_not_execute_entries() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let desktop = home.join(".local/share/applications");
        let images = home.join("Applications");
        let bin = home.join(".local/bin");
        let manual = home.join("opt/NovaPad");
        for path in [&desktop, &images, &bin, &manual] {
            fs::create_dir_all(path).unwrap();
        }
        fs::write(desktop.join("com.vendor.SpaceDesk.desktop"),
            "[Desktop Entry]\nType=Application\nName=Space Desk\nIcon=space-desk\nExec=/opt/desk-launch %u\n").unwrap();
        fs::write(images.join("SampleNotes-2.1-x86_64.AppImage"), b"").unwrap();
        fs::write(images.join("Simple.AppImage"), b"").unwrap();
        let script = bin.join("mini-test-tool");
        fs::write(&script, b"exit 1").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        let inv = discover(home);
        assert_eq!(inv.installed("Sample Notes"), Some(Method::AppImage));
        assert_eq!(inv.installed("simple"), Some(Method::AppImage));
        assert_eq!(inv.installed("mini-test-tool"), Some(Method::Path));
        assert_eq!(inv.installed("desk-launch"), Some(Method::Desktop));
        assert_eq!(inv.icon("Space Desk"), Some("space-desk"));
        assert_eq!(inv.installed("NovaPad"), Some(Method::Manual));
    }
}
