use anyhow::{Context, Result, ensure};
use std::{io, path::Path, process::Stdio, time::Duration};
use tokio::{process::Command, time::timeout};

pub fn available(tool: &str) -> bool {
    Path::new("/usr/bin").join(tool).symlink_metadata().is_ok()
}

// Landlock ABI 3. Deny writes, truncation, removal, creation and cross-directory
// references in query children, even if a tool tries to refresh a cache.
// The GUI and explicitly confirmed package transactions never enter this domain.
fn read_only() -> io::Result<()> {
    const WRITE: u64 = (1 << 1) | (0x3ff << 4) | (1 << 14);
    // SAFETY: the first field of landlock_ruleset_attr is a u64. We pass that
    // exact length and no borrowed pointer outlives the syscall. This runs
    // after fork and uses only raw syscalls and errno, with no heap allocation.
    unsafe {
        let fd = libc::syscall(
            libc::SYS_landlock_create_ruleset,
            &WRITE as *const u64,
            8_usize,
            0,
        );
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let ok = libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
            && libc::syscall(libc::SYS_landlock_restrict_self, fd, 0) == 0;
        let result = if ok {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        };
        libc::close(fd as i32);
        result
    }
}

pub async fn run(tool: &str, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new(Path::new("/usr/bin").join(tool));
    cmd.stdin(Stdio::null())
        .kill_on_drop(true)
        .current_dir("/")
        .env("LC_ALL", "C")
        .env("PATH", "/usr/bin:/bin")
        .env_remove("APT_CONFIG")
        .env_remove("LD_PRELOAD")
        .env_remove("LD_LIBRARY_PATH");
    // SAFETY: see read_only. No other pre-exec hooks are installed.
    unsafe {
        cmd.pre_exec(read_only);
    }
    // The full APT index requires temporary extraction of signed Release files.
    // Resolve only the installed graph, without reading repositories or rebuilding caches.
    if tool == "apt-get" {
        cmd.args([
            "-o",
            "Dir::Etc::sourcelist=-",
            "-o",
            "Dir::Etc::sourceparts=-",
            "-o",
            "Dir::Cache::pkgcache=",
            "-o",
            "Dir::Cache::srcpkgcache=",
        ]);
    }
    let output = timeout(
        Duration::from_secs(if tool == "snap" { 3 } else { 12 }),
        cmd.args(args).output(),
    )
    .await?
    .with_context(|| tool.to_owned())?;
    ensure!(
        output.status.success()
            || (tool == "pacman"
                && args[0].starts_with("-Q")
                && output.status.code() == Some(1)
                && output.stderr.is_empty()),
        "{tool}: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?)
}
