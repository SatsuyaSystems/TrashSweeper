use crate::{
    AppWindow, Ui,
    view::{self, Plan, State, tr},
};
use anyhow::{Context, Result, ensure};
use cleantrace_cleaner::Trash;
use cleantrace_core::{Finding, Location, fs};
use cleantrace_packages::Package;
use cleantrace_storage::{Action, Event, Store};
use slint::{ComponentHandle, Image};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::task::spawn_blocking;

pub type Shared = Rc<RefCell<State>>;

pub fn error(ui: &Ui, e: anyhow::Error) {
    ui.set_modal(0);
    ui.invoke_message(
        tr(ui.get_de(), "Aktion fehlgeschlagen", "Action failed").into(),
        format!("{e:#}").into(),
    );
}

struct Results {
    items: Vec<Finding>,
    packages: Vec<Package>,
    icons: HashMap<String, (Vec<u8>, &'static str)>,
    warnings: String,
}

async fn scan_home(
    store: Store,
    cancel: Arc<AtomicBool>,
    updates: tokio::sync::mpsc::UnboundedSender<(f32, String)>,
    de: bool,
) -> Result<Results> {
    let discovery = tokio::select! {
        result = cleantrace_packages::discover(store.home()) => result,
        _ = async { while !cancel.load(Relaxed) {tokio::time::sleep(Duration::from_millis(100)).await;} } =>
            anyhow::bail!("cancelled"),
    };
    let _ = updates.send((
        0.2,
        tr(de, "Ordner werden geprüft …", "Checking folders …").into(),
    ));
    spawn_blocking(move || {
        let settings = store.settings()?;
        let mut warnings = discovery.inventory.warnings.clone();
        let last = AtomicUsize::new(0);
        let report = cleantrace_core::scan(
            store.home(),
            &discovery.inventory,
            &settings.exclusions,
            &cancel,
            |p| {
                let percent = p.completed * 77 / p.total.max(1);
                if percent > last.fetch_max(percent, Relaxed) {
                    let info = format!(
                        "{} / {}  ·  {}",
                        p.completed,
                        p.total,
                        p.path.file_name().unwrap_or_default().to_string_lossy()
                    );
                    let _ = updates.send((0.2 + percent as f32 * 0.01, info));
                }
            },
        )?;
        ensure!(!cancel.load(Relaxed), "cancelled");
        if report.skipped > 0 {
            warnings.push(format!(
                "{} {}",
                report.skipped,
                tr(
                    de,
                    "Pfade übersprungen (Zugriff oder Verknüpfung).",
                    "paths skipped (access or link)."
                )
            ));
        }
        let _ = updates.send((
            0.98,
            tr(de, "App-Symbole werden geladen …", "Loading icons …").into(),
        ));
        let icons = view::icons_for(&report.findings);
        Ok(Results {
            items: report.findings,
            packages: discovery.orphans,
            icons,
            warnings: warnings.join("\n\n"),
        })
    })
    .await?
}

pub fn scan(window: &AppWindow, state: &Shared) {
    let ui = window.global::<Ui>();
    if ui.get_busy() || ui.get_modal() != 0 {
        return;
    }
    let de = ui.get_de();
    if ui.get_scanning() {
        state.borrow().cancel.store(true, Relaxed);
        ui.set_phase(tr(de, "Scan wird abgebrochen …", "Cancelling scan …").into());
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let store = {
        let mut s = state.borrow_mut();
        s.cancel = cancel.clone();
        s.toggle(&ui, -1);
        s.store.clone()
    };
    ui.set_scanning(true);
    ui.set_progress(0.04);
    ui.set_phase(tr(de, "Installierte Anwendungen …", "Installed applications …").into());
    let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(scan_home(store, cancel.clone(), send, de));
    let weak = window.as_weak();
    let st = state.clone();
    slint::spawn_local(async move {
        while let Some((progress, text)) = receive.recv().await {
            let Some(window) = weak.upgrade() else {
                cancel.store(true, Relaxed);
                return;
            };
            let ui = window.global::<Ui>();
            if progress > ui.get_progress() && !cancel.load(Relaxed) {
                ui.set_progress(progress);
                ui.set_phase(text.into());
            }
        }
        let result = task.await;
        let Some(window) = weak.upgrade() else {
            return;
        };
        let ui = window.global::<Ui>();
        ui.set_scanning(false);
        if cancel.load(Relaxed) {
            return;
        }
        match result.map_err(anyhow::Error::from).and_then(|r| r) {
            Ok(results) => {
                let mut s = st.borrow_mut();
                s.packages = results.packages;
                s.findings = results.items;
                s.icons = results
                    .icons
                    .into_iter()
                    .filter_map(|(name, (bytes, format))| {
                        Image::load_from_data(&bytes, Some(format))
                            .ok()
                            .map(|img| (name, img))
                    })
                    .collect();
                ui.set_scanned(true);
                ui.set_last_scan(chrono::Local::now().format("%H:%M").to_string().into());
                ui.set_warnings(results.warnings.into());
                ui.set_progress(1.);
                s.overview(&ui);
                s.refresh(&ui);
            }
            Err(e) => error(&ui, e),
        }
    })
    .expect("running Slint event loop");
}

pub fn open(window: &AppWindow, state: &Shared, id: usize) -> Result<()> {
    let s = state.borrow();
    let f = s.findings.get(id).context("entry missing")?;
    let (loc, name) = Location::resolve(s.store.home(), &f.path).context("invalid entry")?;
    let parent = fs::subdir(fs::home(s.store.home())?, loc.directory().as_ref())?;
    let meta = fs::stat(&parent, name.as_ref())?;
    ensure!(
        meta.st_dev == f.snapshot.device
            && meta.st_ino == f.snapshot.inode
            && matches!(
                fs::kind(&meta),
                rustix::fs::FileType::RegularFile | rustix::fs::FileType::Directory
            ),
        "entry changed"
    );
    // Open a directory only. Never hand a file to its associated executable.
    let folder = if f.snapshot.directory {
        &f.path
    } else {
        f.path.parent().unwrap()
    };
    fs::directory(folder)?;
    let mut child = tokio::process::Command::new("/usr/bin/xdg-open")
        .arg(folder)
        .spawn()?;
    let weak = window.as_weak();
    let task = tokio::spawn(async move { child.wait().await });
    slint::spawn_local(async move {
        let output = task.await;
        if let Some(window) = weak.upgrade()
            && !matches!(output,Ok(Ok(status)) if status.success())
        {
            let ui = window.global::<Ui>();
            error(
                &ui,
                anyhow::anyhow!(tr(
                    ui.get_de(),
                    "Dateimanager nicht verfügbar.",
                    "File manager unavailable."
                )),
            );
        }
    })?;
    Ok(())
}

#[derive(Default)]
struct Outcome {
    moved: Vec<PathBuf>,
    removed: Option<Package>,
    failures: Vec<String>,
    restored: bool,
}

async fn execute(store: Store, plan: Plan) -> Result<Outcome> {
    let trash = Trash::new(store.clone());
    let mut outcome = Outcome::default();
    match plan {
        Plan::Package(package) => {
            let event = Event::new(
                Action::Package,
                format!("{} · {}", package.method().label(false), package.name()),
            );
            store.record(&event)?;
            let removal = package.remove_confirmed().await;
            store.finish(event, removal)?;
            outcome.removed = Some(package);
        }
        Plan::Restore(event) => {
            spawn_blocking(move || trash.restore(&event.key)).await??;
            outcome.restored = true;
        }
        Plan::Move(items) => {
            return spawn_blocking(move || {
                for f in items {
                    match trash.move_item(&f) {
                        Ok(()) => outcome.moved.push(f.path),
                        Err(e) => outcome
                            .failures
                            .push(format!("{}\n{e:#}", f.path.display())),
                    }
                }
                Ok(outcome)
            })
            .await?;
        }
    }
    Ok(outcome)
}

pub fn confirm(window: &AppWindow, state: &Shared) {
    let ui = window.global::<Ui>();
    if ui.get_modal() != 2 || ui.get_scanning() || ui.get_busy() {
        return;
    }
    let Some(plan) = state.borrow_mut().plan.take() else {
        return;
    };
    let de = ui.get_de();
    let message = match plan {
        Plan::Package(_) => tr(
            de,
            "Prüfe Abhängigkeiten und warte auf Freigabe …",
            "Checking dependencies and awaiting authorization …",
        ),
        Plan::Move(_) => tr(
            de,
            "Prüfe Pfade und verschiebe die Auswahl …",
            "Validating paths and moving selected items …",
        ),
        Plan::Restore(_) => tr(de, "Stelle Eintrag wieder her …", "Restoring item …"),
    };
    ui.set_modal(0);
    ui.set_phase(message.into());
    ui.set_busy(true);
    let st = state.clone();
    let weak = window.as_weak();
    let task = tokio::spawn(execute(state.borrow().store.clone(), plan));
    slint::spawn_local(async move {
        let result = task.await;
        let Some(window) = weak.upgrade() else {
            return;
        };
        let ui = window.global::<Ui>();
        let mut s = st.borrow_mut();
        ui.set_busy(false);
        let status = result.map_err(anyhow::Error::from).and_then(|r| r);
        let mut failures = vec![];
        match status {
            Ok(outcome) => {
                s.findings.retain(|f| !outcome.moved.contains(&f.path));
                if let Some(ref removed) = outcome.removed {
                    s.packages.retain(|p| p != removed);
                }
                if outcome.restored || outcome.removed.is_some() {
                    ui.invoke_message(
                        tr(de, "Vorgang abgeschlossen", "Action completed").into(),
                        tr(
                            de,
                            "Starte einen neuen Scan, um die Ergebnisse zu aktualisieren.",
                            "Run another scan to refresh the results.",
                        )
                        .into(),
                    );
                }
                failures = outcome.failures;
            }
            Err(e) => failures.push(format!("{e:#}")),
        }
        if let Err(e) = s.reload() {
            failures.push(e.to_string());
        }
        s.selected.clear();
        s.overview(&ui);
        s.refresh(&ui);
        if !failures.is_empty() {
            ui.invoke_message(
                tr(de, "Vorgang nicht vollständig", "Action incomplete").into(),
                failures.join("\n\n").into(),
            );
        }
    })
    .expect("running Slint event loop");
}
