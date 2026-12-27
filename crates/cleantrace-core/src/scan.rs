use crate::{Category, Inventory, Location, Verdict, excluded, fs, identity, protected, rules};
use anyhow::{Result, ensure};
use rayon::prelude::*;
use rustix::{
    fs::{FileType, Stat},
    io::Errno,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, hash_map::DefaultHasher},
    ffi::OsStr,
    hash::{Hash, Hasher},
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub device: u64,
    pub inode: u64,
    pub bytes: u64,
    pub files: u64,
    pub modified: i64,
    pub blocked: bool,
    pub directory: bool,
    pub preview: Vec<String>,
    stamp: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub name: String,
    pub icon: String,
    pub path: PathBuf,
    pub location: Location,
    pub snapshot: Snapshot,
    pub verdict: Verdict,
    // Preserve the original decision even if a caller edits public display fields.
    approved: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Safety {
    Blocked,
    CheckCache,
    CheckPersonalData,
}

impl Finding {
    pub fn safety(&self) -> Safety {
        if !self.can_move() {
            Safety::Blocked
        } else if self.location == Location::Cache {
            Safety::CheckCache
        } else {
            Safety::CheckPersonalData
        }
    }

    pub fn can_move(&self) -> bool {
        self.approved.as_ref() == Some(&self.path)
            && !self.snapshot.blocked
            && self.verdict.category != Category::Protected
            && (self.location == Location::Cache
                || matches!(self.verdict.category, Category::Orphan | Category::Possible))
    }

    /// Only read text when the user explicitly opens the details. A scan only
    /// collects names and metadata. Refuse changed, shared and executable files.
    pub fn preview_text(&self, home: &Path) -> Option<String> {
        use std::io::Read;
        if self.snapshot.directory || self.verdict.category == Category::Protected {
            return None;
        }
        let (location, name) = Location::resolve(home, &self.path)?;
        let ext = self.path.extension()?.to_str()?.to_ascii_lowercase();
        if protected(location, name)
            || !matches!(
                ext.as_str(),
                "txt" | "log" | "json" | "ini" | "conf" | "toml" | "yaml" | "yml" | "xml" | "md"
            )
        {
            return None;
        }
        let dir = fs::subdir(fs::home(home).ok()?, Path::new(location.directory())).ok()?;
        let file = fs::file(&dir, Path::new(name)).ok()?;
        let st = rustix::fs::fstat(&file).ok()?;
        if st.st_nlink != 1
            || st.st_mode & 0o111 != 0
            || stamp(&st, name.as_ref(), 0) != self.snapshot.stamp
        {
            return None;
        }
        let mut bytes = vec![];
        file.take(4096).read_to_end(&mut bytes).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        if text.chars().any(|c| c.is_control() && !c.is_whitespace()) {
            return None;
        }
        Some(text.into_owned())
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub skipped: usize,
}

#[derive(Debug, Clone)]
pub struct Progress {
    pub completed: usize,
    pub total: usize,
    pub path: PathBuf,
}

fn stamp(st: &Stat, name: &OsStr, parent: u64) -> u64 {
    let mut h = DefaultHasher::new();
    (
        parent,
        name,
        st.st_dev,
        st.st_ino,
        st.st_mode,
        st.st_uid,
        st.st_size,
        st.st_mtime,
        st.st_mtime_nsec,
        st.st_ctime,
        st.st_ctime_nsec,
    )
        .hash(&mut h);
    h.finish()
}

struct Walker<'a> {
    snapshot: Snapshot,
    cancel: &'a AtomicBool,
    uid: u32,
}

impl Walker<'_> {
    fn walk(
        &mut self,
        parent: &OwnedFd,
        path: &Path,
        st: &Stat,
        depth: usize,
        parent_id: u64,
    ) -> Result<()> {
        let kind = fs::kind(st);
        let id = stamp(st, path.as_os_str(), parent_id);
        let snap = &mut self.snapshot;
        snap.stamp ^= id;
        if kind == FileType::Symlink {
            return Ok(());
        }
        if st.st_uid != self.uid
            || depth > 64
            || !matches!(kind, FileType::RegularFile | FileType::Directory)
        {
            snap.blocked = true;
            return Ok(());
        }
        snap.modified = snap.modified.max(st.st_mtime);
        if depth == 1 && snap.preview.len() < 8 {
            let item = path.to_string_lossy().replace(char::is_control, "�");
            snap.preview.push(if kind == FileType::Directory {
                format!("{item}/")
            } else {
                item
            });
        }
        if depth > 0
            && matches!(
                path.to_str(),
                Some(
                    ".ssh"
                        | ".gnupg"
                        | ".git"
                        | ".aws"
                        | ".kube"
                        | "keyrings"
                        | "id_rsa"
                        | "id_ed25519"
                        | ".password-store"
                )
            )
        {
            snap.blocked = true;
            return Ok(());
        }
        if kind == FileType::RegularFile {
            snap.files += 1;
            // Do not attribute blocks shared with other hard links to this entry.
            if st.st_nlink == 1 {
                snap.bytes = snap.bytes.saturating_add(st.st_blocks as u64 * 512);
            }
            return Ok(());
        }
        let dir = fs::subdir(parent, path)?;
        ensure!(
            rustix::fs::fstat(&dir)?.st_ino == st.st_ino,
            "directory changed"
        );
        for entry in fs::entries(&dir)? {
            if self.cancel.load(Relaxed) {
                anyhow::bail!("cancelled");
            }
            let entry = entry?;
            let name = fs::name(&entry);
            match fs::stat(&dir, name) {
                Ok(child) => {
                    if self
                        .walk(&dir, Path::new(name), &child, depth + 1, id)
                        .is_err()
                    {
                        self.snapshot.blocked = true;
                    }
                }
                Err(_) => self.snapshot.blocked = true,
            }
        }
        Ok(())
    }
}

pub fn inspect(parent: &OwnedFd, name: &str, cancel: &AtomicBool) -> Result<Snapshot> {
    let st = fs::stat(parent, name.as_ref())?;
    ensure!(
        matches!(fs::kind(&st), FileType::Directory | FileType::RegularFile),
        "not a regular entry"
    );
    let mut walker = Walker {
        cancel,
        uid: rustix::process::geteuid().as_raw(),
        snapshot: basic(&st),
    };
    if walker.walk(parent, Path::new(name), &st, 0, 0).is_err() {
        walker.snapshot.blocked = true;
    }
    Ok(walker.snapshot)
}

fn basic(st: &Stat) -> Snapshot {
    Snapshot {
        device: st.st_dev,
        inode: st.st_ino,
        bytes: 0,
        files: 0,
        modified: st.st_mtime,
        directory: fs::kind(st) == FileType::Directory,
        blocked: false,
        stamp: 0,
        preview: Vec::new(),
    }
}

impl Snapshot {
    pub fn same_tree(&self, other: &Self) -> bool {
        self.device == other.device
            && self.inode == other.inode
            && self.stamp == other.stamp
            && self.bytes == other.bytes
            && self.files == other.files
            && !self.blocked
            && !other.blocked
    }
}

/// A read-only scan. Only the top level is parallel, bounding concurrent opens.
pub fn scan(
    home: &Path,
    inventory: &Inventory,
    exclusions: &BTreeSet<PathBuf>,
    cancel: &AtomicBool,
    progress: impl Fn(Progress) + Sync,
) -> Result<Report> {
    let base = fs::home(home)?;
    let mut work = Vec::new();
    let mut skipped = 0;
    for location in Location::ALL {
        let dir = match fs::subdir(&base, Path::new(location.directory())) {
            Ok(dir) => dir,
            Err(Errno::NOENT) => continue,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        let dir = std::sync::Arc::new(dir);
        for entry in fs::entries(&dir)? {
            if cancel.load(Relaxed) {
                anyhow::bail!("cancelled");
            }
            let Ok(entry) = entry else {
                skipped += 1;
                continue;
            };
            let Some(name) = fs::name(&entry).to_str().filter(|n| location.accepts(n)) else {
                continue;
            };
            let path = home.join(location.directory()).join(name);
            if excluded(exclusions, &path) {
                continue;
            }
            let Ok(st) = fs::stat(&dir, name.as_ref()) else {
                skipped += 1;
                continue;
            };
            if fs::kind(&st) != FileType::Directory
                && (location == Location::Hidden || fs::kind(&st) != FileType::RegularFile)
            {
                continue;
            }
            work.push((location, dir.clone(), name.to_owned(), path, st));
        }
    }

    let total = work.len();
    let done = AtomicUsize::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()?;
    let mut findings: Vec<_> = pool.install(|| {
        work.into_par_iter()
            .filter_map(|(location, dir, name, path, st)| {
                if cancel.load(Relaxed) {
                    return None;
                }
                let mut snapshot = if protected(location, &name) && location != Location::Bin {
                    basic(&st) // Never descend into key stores or private/system directories.
                } else {
                    inspect(&dir, &name, cancel).ok()?
                };
                snapshot.preview.sort();
                let verdict = rules::classify(
                    location,
                    &name,
                    now.saturating_sub(snapshot.modified) >= 90 * 86400,
                    snapshot.blocked,
                    inventory,
                );
                progress(Progress {
                    completed: done.fetch_add(1, Relaxed) + 1,
                    total,
                    path: path.clone(),
                });
                let approved = (verdict.category != Category::Protected
                    && (location == Location::Cache
                        || matches!(verdict.category, Category::Possible | Category::Orphan)))
                .then(|| path.clone());
                let title = identity(&name).unwrap_or_else(|| name.trim_start_matches('.'));
                Some(Finding {
                    name: if title.is_empty() {
                        name.clone()
                    } else {
                        title.into()
                    },
                    icon: inventory.icon(&name).unwrap_or(&name).into(),
                    location,
                    path,
                    snapshot,
                    verdict,
                    approved,
                })
            })
            .collect()
    });
    ensure!(!cancel.load(Relaxed), "cancelled");
    skipped += total - findings.len();
    findings.sort_by(|a, b| {
        a.verdict
            .category
            .cmp(&b.verdict.category)
            .then(b.snapshot.bytes.cmp(&a.snapshot.bytes))
            .then(a.path.cmp(&b.path))
    });
    Ok(Report { findings, skipped })
}
