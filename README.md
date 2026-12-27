<p align="center">
  <img src="crates/cleantrace-ui/ui/icons/mark.svg" width="100" alt="TrashSweeper logo">
</p>

<h1 align="center">TrashSweeper</h1>
<p align="center">Find what uninstalled Linux apps left behind. Review every path before moving anything to the Trash.</p>
<p align="center">
  <a href="https://github.com/SatsuyaSystems/TrashSweeper/releases/latest"><strong>Download for Linux</strong></a>
  · <a href="#build-from-source">Build from source</a>
  · <a href="README.de.md">Deutsch</a>
</p>

![TrashSweeper dashboard showing sample storage usage](docs/overview.png)

TrashSweeper is a native Rust and Slint desktop app for Wayland and X11. It compares files in your home directory with installed applications, package records and uninstall history. Each result shows what the scanner found and why it assigned a category.

**Start with a read-only scan.** Nothing is selected by default. Check the file preview and the full path, then choose which items to move. You can restore them from the Trash page as long as they remain in the system Trash.

[Compact dark theme](docs/compact-dark.png) · [Example scan results in German](docs/ergebnisse.png)

## Install on Linux

Download the appropriate **x86-64** asset from [Releases](https://github.com/SatsuyaSystems/TrashSweeper/releases/latest). The prebuilt binaries require glibc 2.35 or later. On older distributions, use the source build below. The UI supports English and German.

**Debian and Ubuntu** users can install the local package from the download directory.

```sh
sudo apt install ./trashsweeper_0.1.0_amd64.deb
```

**Other distributions** can extract the archive and run the binary directly as a regular user.

```sh
tar -xzf TrashSweeper-0.1.0-linux-x86_64.tar.gz
cd TrashSweeper-0.1.0-linux-x86_64
./trashsweeper
```

To verify a downloaded file, save the release's `SHA256SUMS` in the same directory and run `sha256sum --check --ignore-missing SHA256SUMS`.

## Review a scan

- **Overview** shows disk usage, estimated reclaimable space and recent activity. Start a scan with **F5** and cancel it with **Esc**.
- **App leftovers** and **Cache cleanup** let you search, filter and sort results. Open a row to inspect the path, size, last modification, file count, installation method and confidence. Exclude paths you want to keep. Manage exclusions in **Settings**.
- **Orphaned packages** lists unused dependencies reported by the package manager. Each package needs a separate confirmation and a fresh dependency check. A system authorization prompt applies only to the package operation. Package removal affects the whole system and cannot be undone through TrashSweeper.
- **Trash** lists items moved by TrashSweeper. Restoring an item will never overwrite a new file at the original path. Disk space is reclaimed only after you empty the system Trash.
- **History** records moves, restores, package actions and failures. **Ctrl+1** through **Ctrl+7** switch pages.

### How to read the confidence score

The percentage describes confidence in the classification. Even a confirmed uninstall can leave important personal files behind.

| Classification | Evidence | Confidence |
| --- | --- | --- |
| Orphaned | An uninstall record and no matching installed app | 91–98% |
| Possibly orphaned | A sandbox ID missing from a successful inventory, or an inactive profile of a known app | 55–80% |
| Installed | A matching package, executable, desktop entry or manual installation | 80–98% |
| Protected | A sensitive location, local executable, unsafe tree or incomplete access | 100% for the block |
| Unknown | Insufficient evidence | 0% |

A missing package name alone cannot establish an uninstall. Outside the cache, only orphaned and possibly orphaned results can be selected. In the cache, unprotected entries can be selected manually even for installed apps. Close affected apps first. The confirmation lists every selected path, including rows hidden by a filter.

### Scope and safeguards

TrashSweeper checks `~/.config`, `~/.cache`, `~/.local/share`, `~/.local/state`, `~/.local/bin`, `~/.var/app`, `~/snap` and hidden directories immediately under your home directory. It estimates space using allocated file blocks and omits shared hard links. Sensitive directories are skipped. The scanner uses up to four Rayon threads.

The inventory combines Pacman and foreign packages including possible AUR installs, APT/DPKG, RPM/DNF, Flatpak, Snap, AppImages, desktop files, executables on PATH and common manual installation directories. Unusual portable installations and incomplete logs can affect results. Aliases help identify application data. A package action requires an exact installed package name.

- The GUI refuses to run as root. The scanner does not follow symbolic links. Links inside a moved folder remain links.
- Before a move, the cleaner rechecks the approved root, exclusions, owner, device, inode and tree metadata. It refuses to copy across filesystems or fall back to permanent deletion.
- The [FreeDesktop Trash](https://specifications.freedesktop.org/trash-spec/latest/) must be on the same filesystem and inside your home directory. The default path is `~/.local/share/Trash`.
- Settings and exclusions live in `~/.config/trashsweeper/settings.json`. The journal at `~/.local/state/trashsweeper/history.jsonl` includes original paths and is used for recovery. Keep the journal and the corresponding Trash metadata if you plan to restore items.
- The scanner requires [openat2](https://man7.org/linux/man-pages/man2/openat2.2.html). External inventory commands require [Landlock](https://man7.org/linux/man-pages/man7/landlock.7.html) ABI 3 or newer to enforce read-only access. Failed queries appear under **Notes**.

## Build from source

Use Rust 1.95 or newer, Cargo, a C linker, pkg-config and Fontconfig development files. The GUI uses Slint's Winit backend with software rendering. Install the system runtime libraries for Wayland or X11 and xkbcommon. Noto Sans is recommended. Opening folders uses `xdg-open`. Package removal requires `pkexec` and a working Polkit agent.

```sh
git clone https://github.com/SatsuyaSystems/TrashSweeper.git
cd TrashSweeper
cargo build --workspace --release --locked
./target/release/trashsweeper
```

To install the application menu entry for your account, make sure your desktop session includes `~/.local/bin` in PATH.

```sh
install -Dm755 target/release/trashsweeper "$HOME/.local/bin/trashsweeper"
install -Dm644 crates/cleantrace-ui/ui/icons/mark.svg "$HOME/.local/share/icons/hicolor/scalable/apps/trashsweeper.svg"
install -Dm644 packaging/trashsweeper.desktop "$HOME/.local/share/applications/trashsweeper.desktop"
```

### Workspace

| Crate | Responsibility |
| --- | --- |
| [cleantrace-core](crates/cleantrace-core) | Parallel filesystem scans, matching and classification |
| [cleantrace-packages](crates/cleantrace-packages) | Application inventory, dependency checks and package actions |
| [cleantrace-storage](crates/cleantrace-storage) | Settings and action journal |
| [cleantrace-cleaner](crates/cleantrace-cleaner) | Path validation, Trash and restore |
| [cleantrace-ui](crates/cleantrace-ui) | Native Slint components, localization and Tokio tasks |

### Tests

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test -p cleantrace-packages host_inventory -- --ignored --nocapture
```

File operations use temporary directories in tests. The last command separately checks the host's available package managers with read-only queries. Tests never uninstall system packages.

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev/)
