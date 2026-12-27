//! Reversible, same-filesystem moves into the FreeDesktop home trash.
//! There is deliberately no permanent-delete or cross-device copy fallback.
use anyhow::{Context, Result, ensure};
use cleantrace_core::{Finding, Location, excluded, fs, inspect, protected};
use cleantrace_storage::{Action, Event, Stage, Store};
use rustix::fs::{self as sys, AtFlags, Mode, OFlags, RenameFlags};
use std::{
    collections::HashSet,
    fs::File,
    io::{Read, Write},
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

#[derive(Clone)]
pub struct Trash {
    store: Store,
    root: PathBuf,
}

fn escaped(path: &str) -> String {
    use std::fmt::Write;
    let mut result = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            result.push(byte as char);
        } else {
            write!(result, "%{byte:02X}").unwrap();
        }
    }
    result
}

fn valid_key(key: &str) -> bool {
    key.starts_with("ts-")
        && key.len() <= 100
        && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

fn same_entry(dir: &OwnedFd, name: &str, event: &Event) -> Result<()> {
    let st = fs::stat(dir, name.as_ref())?;
    ensure!(
        matches!(
            fs::kind(&st),
            sys::FileType::RegularFile | sys::FileType::Directory
        ) && st.st_uid == rustix::process::geteuid().as_raw()
            && st.st_dev == event.device
            && st.st_ino == event.inode,
        "entry changed: {}",
        event.target
    );
    Ok(())
}

impl Trash {
    pub fn new(store: Store) -> Self {
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|_| std::env::var_os("HOME").as_deref() == Some(store.home().as_os_str()))
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| store.home().join(".local/share"));
        Self {
            root: data.join("Trash"),
            store,
        }
    }

    fn dirs(&self, create: bool) -> Result<(OwnedFd, OwnedFd)> {
        let root = self
            .root
            .strip_prefix(self.store.home())
            .context("trash is outside home")?;
        if create {
            Ok((
                self.store.private_dir(&root.join("files"))?,
                self.store.private_dir(&root.join("info"))?,
            ))
        } else {
            let home = fs::home(self.store.home())?;
            Ok((
                fs::subdir(&home, &root.join("files"))?,
                fs::subdir(&home, &root.join("info"))?,
            ))
        }
    }

    fn parent<'a>(&self, path: &'a Path) -> Result<(OwnedFd, &'a str)> {
        let home = self.store.home();
        let (location, name) = Location::resolve(home, path).context("outside scan roots")?;
        ensure!(
            !protected(location, name)
                && !path.starts_with(&self.root)
                && !self.root.starts_with(path),
            "protected path"
        );
        let parent = fs::subdir(fs::home(home)?, Path::new(location.directory()))?;
        ensure!(
            sys::fstat(&parent)?.st_uid == rustix::process::geteuid().as_raw(),
            "foreign parent"
        );
        Ok((parent, name))
    }

    /// The caller must obtain explicit confirmation for precisely these findings.
    pub fn move_item(&self, item: &Finding) -> Result<()> {
        let mut event = Event::new(
            Action::Trash,
            item.path.to_str().context("invalid path")?.to_owned(),
        );
        event.bytes = item.snapshot.bytes;
        event.device = item.snapshot.device;
        event.inode = item.snapshot.inode;
        self.store.record(&event)?;
        let result = self.move_checked(item, &event);
        self.store.finish(event, result)
    }

    fn move_checked(&self, item: &Finding, event: &Event) -> Result<()> {
        ensure!(item.can_move(), "not eligible");
        let (src, name) = self.parent(&item.path)?;
        ensure!(
            !excluded(&self.store.settings()?.exclusions, &item.path),
            "excluded"
        );
        let current = inspect(&src, name, &AtomicBool::new(false))?;
        ensure!(
            item.snapshot.same_tree(&current),
            "changed since scan: {}",
            event.target
        );
        let (files, info) = self.dirs(true)?;
        let marker = format!("{}.trashinfo", event.key);
        let mut file = File::from(sys::openat(
            &info,
            marker.as_str(),
            OFlags::CREATE | OFlags::WRONLY | OFlags::CLOEXEC | OFlags::EXCL | OFlags::NOFOLLOW,
            Mode::RUSR | Mode::WUSR,
        )?);
        let result = (|| -> Result<()> {
            writeln!(
                file,
                "[Trash Info]\nPath={}\nDeletionDate={}",
                escaped(&event.target),
                chrono::Local::now().format("%Y-%m-%dT%H:%M:%S")
            )?;
            file.sync_all()?;
            sys::fsync(&info)?;
            ensure!(
                !excluded(&self.store.settings()?.exclusions, &item.path),
                "excluded"
            );
            let (fresh, _) = self.parent(&item.path)?;
            ensure!(
                sys::fstat(&fresh)?.st_ino == sys::fstat(&src)?.st_ino,
                "parent changed"
            );
            same_entry(&fresh, name, event)?;
            sys::renameat_with(
                &fresh,
                name,
                &files,
                event.key.as_str(),
                RenameFlags::NOREPLACE,
            )?;
            Ok(())
        })();
        if result.is_err() {
            // This process created the sidecar with O_EXCL. Never unlink the payload.
            if fs::stat(&info, marker.as_ref())
                .is_ok_and(|st| sys::fstat(&file).is_ok_and(|f| f.st_ino == st.st_ino))
            {
                let _ = sys::unlinkat(&info, marker.as_str(), AtFlags::empty());
            }
        }
        result?;
        sys::fsync(&files)?;
        sys::fsync(&src)?;
        Ok(())
    }

    pub fn active(&self, history: &[Event]) -> Vec<Event> {
        let Ok((files, info)) = self.dirs(false) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        history
            .iter()
            .rev()
            .filter(|e| {
                if e.action == Action::Restore && e.stage == Stage::Success {
                    seen.insert(&e.key);
                }
                e.action == Action::Trash
                    && valid_key(&e.key)
                    && seen.insert(&e.key)
                    && same_entry(&files, &e.key, e).is_ok()
                    && fs::file(&info, Path::new(&format!("{}.trashinfo", e.key))).is_ok()
            })
            .cloned()
            .collect()
    }

    pub fn restore(&self, key: &str) -> Result<()> {
        let mut event = self
            .active(&self.store.history()?)
            .into_iter()
            .find(|e| e.key == key)
            .context("trash item unavailable")?;
        event.action = Action::Restore;
        event.stage = Stage::Started;
        event.time = chrono::Local::now().timestamp();
        event.detail.clear();
        self.store.record(&event)?;
        let result = self.restore_checked(&event);
        self.store.finish(event, result)
    }

    fn restore_checked(&self, event: &Event) -> Result<()> {
        let (files, info) = self.dirs(false)?;
        let marker = format!("{}.trashinfo", event.key);
        let file = fs::file(&info, Path::new(&marker))?;
        let original = sys::fstat(&file)?;
        let mut text = String::new();
        file.take(16384).read_to_string(&mut text)?;
        ensure!(
            text.lines().nth(1) == Some(&format!("Path={}", escaped(&event.target))),
            "trash metadata changed"
        );
        // The destination comes only from the journal, never from .trashinfo.
        let (dst, name) = self.parent(Path::new(&event.target))?;
        same_entry(&files, &event.key, event)?;
        sys::renameat_with(
            &files,
            event.key.as_str(),
            &dst,
            name,
            RenameFlags::NOREPLACE,
        )
        .context("cannot restore without overwriting existing data")?;
        sys::fsync(&dst)?;
        sys::fsync(&files)?;
        if fs::stat(&info, marker.as_ref()).is_ok_and(|st| st.st_ino == original.st_ino) {
            sys::unlinkat(&info, marker.as_str(), AtFlags::empty())?;
            sys::fsync(&info)?;
        }
        Ok(())
    }
}
