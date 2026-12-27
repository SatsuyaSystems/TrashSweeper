//! Settings are replaced atomically. Cleanup events are journaled before mutation.
use anyhow::{Context, Result, ensure};
use cleantrace_core::fs;
use rustix::{
    fs::{self as sys, AtFlags, FlockOperation, Mode, OFlags},
    io::Errno,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{BufRead, BufReader, Write},
    os::fd::OwnedFd,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const CONFIG: &str = ".config/trashsweeper";
const STATE: &str = ".local/state/trashsweeper";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub german: bool,
    pub dark: bool,
    pub exclusions: BTreeSet<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(|k| std::env::var(k).ok())
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        Self {
            german: locale.starts_with("de") || locale.is_empty() || locale.starts_with('C'),
            dark: false,
            exclusions: BTreeSet::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Action {
    Trash,
    Restore,
    Package,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Stage {
    Started,
    Success,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub time: i64,
    pub action: Action,
    pub stage: Stage,
    pub target: String,
    pub key: String,
    pub bytes: u64,
    pub device: u64,
    pub inode: u64,
    pub detail: String,
}

pub fn unique_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "ts-{:x}-{:x}-{:x}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

impl Event {
    pub fn new(action: Action, target: String) -> Self {
        Self {
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64,
            action,
            stage: Stage::Started,
            target,
            key: unique_id(),
            bytes: 0,
            device: 0,
            inode: 0,
            detail: String::new(),
        }
    }
}

#[derive(Clone)]
pub struct Store {
    home: PathBuf,
}

impl Store {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into() }
    }
    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn private_dir(&self, relative: &Path) -> Result<OwnedFd> {
        ensure!(relative.components().next().is_some(), "empty directory");
        let mut dir = fs::home(&self.home)?;
        // Shared ancestor folders on user-private-group systems often use 0775.
        // Check ownership on every component and write access at the leaf.
        for part in relative.components() {
            let Component::Normal(name) = part else {
                anyhow::bail!("invalid directory");
            };
            match sys::mkdirat(&dir, name, Mode::RWXU) {
                Ok(()) | Err(Errno::EXIST) => (),
                Err(e) => return Err(e.into()),
            }
            dir = fs::subdir(&dir, Path::new(name))?;
            let metadata = sys::fstat(&dir)?;
            ensure!(
                metadata.st_uid == rustix::process::geteuid().as_raw()
                    && metadata.st_mode & 0o002 == 0,
                "unsafe directory permissions: {}",
                relative.display()
            );
        }
        ensure!(
            sys::fstat(&dir)?.st_mode & 0o022 == 0,
            "unsafe directory permissions: {}",
            relative.display()
        );
        Ok(dir)
    }

    fn read(&self, folder: &str, file: &str) -> Result<Option<File>> {
        let home = fs::home(&self.home)?;
        match fs::file(&home, &Path::new(folder).join(file)) {
            Ok(f) => Ok(Some(f)),
            Err(Errno::NOENT) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn settings(&self) -> Result<Settings> {
        let Some(file) = self.read(CONFIG, "settings.json")? else {
            return Ok(Settings::default());
        };
        Ok(serde_json::from_reader(BufReader::new(file))?)
    }

    pub fn save(&self, settings: &Settings) -> Result<()> {
        let dir = self.private_dir(Path::new(CONFIG))?;
        let temp = unique_id();
        let mut file = File::from(sys::openat(
            &dir,
            temp.as_str(),
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::RUSR | Mode::WUSR,
        )?);
        let mut write = || -> Result<()> {
            serde_json::to_writer_pretty(&file, settings)?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            sys::renameat(&dir, temp.as_str(), &dir, "settings.json")?;
            sys::fsync(&dir)?;
            Ok(())
        };
        let result = (write)();
        if result.is_err() {
            let _ = sys::unlinkat(&dir, temp.as_str(), AtFlags::empty());
        }
        result
    }

    pub fn history(&self) -> Result<Vec<Event>> {
        let Some(file) = self.read(STATE, "history.jsonl")? else {
            return Ok(vec![]);
        };
        sys::flock(&file, FlockOperation::LockShared)?;
        BufReader::new(file)
            .lines()
            .map(|line| Ok(serde_json::from_str(&line?)?))
            .collect()
    }

    pub fn record(&self, event: &Event) -> Result<()> {
        let dir = self.private_dir(Path::new(STATE))?;
        let mut file = File::from(sys::openat(
            &dir,
            "history.jsonl",
            OFlags::CREATE
                | OFlags::APPEND
                | OFlags::WRONLY
                | OFlags::CLOEXEC
                | OFlags::NOFOLLOW
                | OFlags::NONBLOCK,
            Mode::RUSR | Mode::WUSR,
        )?);
        let st = sys::fstat(&file)?;
        ensure!(
            fs::kind(&st) == sys::FileType::RegularFile
                && st.st_nlink == 1
                && st.st_uid == rustix::process::geteuid().as_raw(),
            "unsafe journal"
        );
        sys::flock(&file, FlockOperation::LockExclusive)?;
        let mut data = serde_json::to_vec(event)?;
        data.push(b'\n');
        file.write_all(&data)?;
        file.sync_all()?;
        sys::fsync(&dir)?;
        Ok(())
    }

    pub fn finish(&self, mut event: Event, result: Result<()>) -> Result<()> {
        if let Err(e) = &result {
            event.detail = format!("{e:#}");
            event.stage = Stage::Failed;
        } else {
            event.stage = Stage::Success;
        }
        self.record(&event)
            .context("could not write final journal entry")?;
        result
    }
}
