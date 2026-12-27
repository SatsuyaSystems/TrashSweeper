//! Descriptor-based traversal. Never resolve a symlink, including in ancestors.
use rustix::fs::{self, AtFlags, FileType, Mode, OFlags, ResolveFlags, Stat};
use rustix::io::{Errno, Result};
use std::{
    ffi::OsStr,
    os::{
        fd::{AsFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::{Component, Path},
};

const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::CLOEXEC);
pub const BELOW: ResolveFlags = ResolveFlags::BENEATH
    .union(ResolveFlags::NO_SYMLINKS)
    .union(ResolveFlags::NO_XDEV);

pub fn directory(path: &Path) -> Result<OwnedFd> {
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(Errno::INVAL);
    }
    fs::openat2(
        fs::CWD,
        path,
        DIRECTORY,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )
}

pub fn home(path: &Path) -> Result<OwnedFd> {
    if path.parent().is_none()
        || [
            "/etc", "/proc", "/sys", "/root", "/usr", "/dev", "/boot", "/run", "/var/lib",
        ]
        .iter()
        .any(|dir| path.starts_with(dir))
    {
        return Err(Errno::PERM);
    }
    let dir = directory(path)?;
    if fs::fstat(&dir)?.st_uid != rustix::process::geteuid().as_raw() {
        return Err(Errno::PERM);
    }
    Ok(dir)
}

pub fn subdir(parent: impl AsFd, path: &Path) -> Result<OwnedFd> {
    fs::openat2(
        parent,
        if path.as_os_str().is_empty() {
            Path::new(".")
        } else {
            path
        },
        DIRECTORY,
        Mode::empty(),
        BELOW,
    )
}

pub fn stat(parent: impl AsFd, name: &OsStr) -> Result<Stat> {
    if name.as_bytes().contains(&b'/') || name == "." || name == ".." {
        return Err(Errno::INVAL);
    }
    fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)
}

pub fn kind(st: &Stat) -> FileType {
    FileType::from_raw_mode(st.st_mode)
}

pub fn file(parent: impl AsFd, path: &Path) -> Result<std::fs::File> {
    let fd = fs::openat2(
        parent,
        path,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
        BELOW,
    )?;
    if kind(&fs::fstat(&fd)?) != FileType::RegularFile {
        return Err(Errno::INVAL);
    }
    Ok(fd.into())
}

pub fn entries(dir: impl AsFd) -> Result<impl Iterator<Item = Result<fs::DirEntry>>> {
    Ok(fs::Dir::read_from(dir)?.filter(
        |e| !matches!(e, Ok(entry) if matches!(entry.file_name().to_bytes(), b"." | b"..")),
    ))
}

pub fn name(entry: &fs::DirEntry) -> &OsStr {
    OsStr::from_bytes(entry.file_name().to_bytes())
}

pub fn disk_usage(path: &Path) -> Result<(u64, u64)> {
    let stats = fs::fstatvfs(directory(path)?)?;
    Ok((
        stats.f_blocks * stats.f_frsize,
        stats.f_bavail * stats.f_frsize,
    ))
}
