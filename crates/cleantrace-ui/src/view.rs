use crate::{Row, Ui, disk_chart};
use anyhow::Result;
use chrono::{DateTime, Local};
use cleantrace_cleaner::Trash;
use cleantrace_core::{Explanation, Finding, Location, Safety, fs};
use cleantrace_packages::Package;
use cleantrace_storage::{Action, Event, Settings, Stage, Store};
use slint::{Image, Model, SharedString, VecModel};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    io::Read,
    path::Path,
    rc::Rc,
    sync::{Arc, atomic::AtomicBool},
};

pub(crate) enum Plan {
    Move(Vec<Finding>),
    Restore(Event),
    Package(Package),
}

pub(crate) struct State {
    pub store: Store,
    pub settings: Settings,
    pub findings: Vec<Finding>,
    pub packages: Vec<Package>,
    pub selected: BTreeSet<usize>,
    pub events: Vec<Event>,
    pub trash: Vec<Event>,
    pub cancel: Arc<AtomicBool>,
    pub plan: Option<Plan>,
    pub icons: HashMap<String, Image>,
    rows: Rc<VecModel<Row>>,
}

pub(crate) fn tr(de: bool, german: &'static str, english: &'static str) -> &'static str {
    if de { german } else { english }
}

pub(crate) fn size(bytes: u64, de: bool) -> String {
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB", "PB"] {
        if value < 1000. {
            break;
        }
        value /= 1000.;
        unit = next;
    }
    let text = if value >= 100. || unit == "B" {
        format!("{value:.0} {unit}")
    } else {
        format!("{value:.1} {unit}")
    };
    if de { text.replace('.', ",") } else { text }
}

fn date(time: i64, de: bool, clock: bool) -> String {
    let fmt = match (de, clock) {
        (true, true) => "%d.%m.%Y  ·  %H:%M",
        (false, true) => "%Y-%m-%d  ·  %H:%M",
        (true, false) => "%d.%m.%Y",
        (false, false) => "%Y-%m-%d",
    };
    DateTime::from_timestamp(time, 0)
        .map(|d| d.with_timezone(&Local).format(fmt).to_string())
        .unwrap_or_default()
}

fn label(event: &Event, de: bool) -> String {
    let action = match event.action {
        Action::Trash => tr(de, "In den Papierkorb", "Move to trash"),
        Action::Restore => tr(de, "Wiederherstellung", "Restore"),
        Action::Package => tr(de, "Paketentfernung", "Package removal"),
    };
    let status = match event.stage {
        Stage::Failed => tr(de, " · Fehlgeschlagen", " · Failed"),
        Stage::Started => tr(de, " · Offen", " · Pending"),
        Stage::Success => "",
    };
    format!("{action}{status}")
}

fn short(home: &Path, path: &Path) -> String {
    path.strip_prefix(home).map_or_else(
        |_| path.display().to_string(),
        |name| format!("~/{}", name.display()),
    )
}

fn searchable(query: &str, fields: &[&str]) -> bool {
    query.is_empty() || fields.iter().any(|s| s.to_lowercase().contains(query))
}

fn measured(item: &Finding) -> bool {
    !matches!(
        item.verdict.reason,
        Explanation::Sensitive | Explanation::Unsafe
    )
}

// Decode only system icons. Desktop metadata is an untrusted name, never a path.
// Limit pixel sources to a small set of raster sizes or a packaged vector.
pub(crate) fn icons_for(items: &[Finding]) -> HashMap<String, (Vec<u8>, &'static str)> {
    let mut result = HashMap::new();
    let roots: Vec<_> = [
        "/usr/share/icons/hicolor/48x48/apps",
        "/usr/share/icons/hicolor/64x64/apps",
        "/usr/share/icons/hicolor/128x128/apps",
        "/usr/share/icons/Yaru/48x48/apps",
        "/usr/share/pixmaps",
        "/usr/share/icons/hicolor/scalable/apps",
    ]
    .iter()
    .filter_map(|s| {
        fs::directory(Path::new(s))
            .ok()
            .map(|fd| (fd, if s.contains("scalable") { "svg" } else { "png" }))
    })
    .collect();
    for item in items {
        if result.contains_key(&item.icon) || item.icon.contains('/') {
            continue;
        }
        let name = item.icon.trim_start_matches('.');
        'search: for alias in [
            name.to_owned(),
            name.to_lowercase(),
            item.name.to_lowercase().replace(' ', "-"),
        ] {
            for (root, fmt) in &roots {
                let key = format!("{alias}.{fmt}");
                if let Ok(file) = fs::file(root, Path::new(&key)) {
                    let mut data = Vec::new();
                    if file.take(256 * 1024).read_to_end(&mut data).is_ok()
                        && data.len() < 256 * 1024
                    {
                        result.insert(item.icon.clone(), (data, *fmt));
                        break 'search;
                    }
                }
            }
        }
    }
    result
}

impl State {
    pub fn new(store: Store, ui: &Ui) -> Result<Self> {
        let settings = store.settings()?;
        let rows = Rc::new(VecModel::default());
        ui.set_rows(rows.clone().into());
        ui.set_de(settings.german);
        ui.set_night(settings.dark);
        let mut state = Self {
            store,
            settings,
            rows,
            findings: vec![],
            packages: vec![],
            events: vec![],
            trash: vec![],
            selected: BTreeSet::new(),
            plan: None,
            cancel: Arc::new(AtomicBool::new(false)),
            icons: HashMap::new(),
        };
        state.reload()?;
        state.overview(ui);
        Ok(state)
    }

    pub fn reload(&mut self) -> Result<()> {
        let events = self.store.history()?;
        self.trash = Trash::new(self.store.clone()).active(&events);
        // Keep interrupted actions visible alongside completed and failed ones.
        let mut closed = HashSet::new();
        self.events = events
            .into_iter()
            .rev()
            .filter(|e| {
                let id = (e.key.clone(), e.action as u8);
                if e.stage == Stage::Started {
                    !closed.remove(&id)
                } else {
                    closed.insert(id);
                    true
                }
            })
            .collect();
        Ok(())
    }

    pub fn overview(&self, ui: &Ui) {
        let de = ui.get_de();
        if let Ok((total, free)) = fs::disk_usage(self.store.home()) {
            let used = total.saturating_sub(free);
            let percent = (100. * used as f64 / total.max(1) as f64).round() as i32;
            ui.set_percent(percent);
            ui.set_used(size(used, de).into());
            ui.set_free(size(free, de).into());
            ui.set_capacity(size(total, de).into());
            ui.set_chart(disk_chart(percent, ui.get_night()));
        }
        let (mut apps, mut caches) = (0, 0);
        for item in self.findings.iter().filter(|f| f.can_move()) {
            if item.location == Location::Cache {
                caches += item.snapshot.bytes;
            } else {
                apps += item.snapshot.bytes;
            }
        }
        ui.set_apps(size(apps, de).into());
        ui.set_caches(size(caches, de).into());
        ui.set_packages(self.packages.len().to_string().into());
        ui.set_potential(size(apps + caches, de).into());
        if let Some(e) = self.events.first() {
            ui.set_recent(
                format!(
                    "{}  ·  {}",
                    label(e, de),
                    short(self.store.home(), Path::new(&e.target))
                )
                .into(),
            );
            ui.set_recent_date(date(e.time, de, true).into());
        }
    }

    pub fn go(&mut self, ui: &Ui, page: i32) {
        if ui.get_busy() || ui.get_modal() != 0 {
            return;
        }
        self.selected.clear();
        ui.set_page(page);
        ui.set_filter(0);
        ui.set_query(SharedString::default());
        ui.set_sorting(if page == 1 { 3 } else { 0 });
        self.refresh(ui);
    }

    fn result_row(&self, id: usize, de: bool) -> Row {
        let item = &self.findings[id];
        let icon = self.icons.get(&item.icon);
        let short_name = if item.location == Location::Flatpak {
            item.name.rsplit('.').next().unwrap_or(&item.name)
        } else {
            &item.name
        };
        let initial = short_name
            .chars()
            .find(|c| c.is_alphabetic())
            .map(|c| c.to_uppercase().collect::<String>())
            .unwrap_or_default();
        Row {
            id: id as i32,
            title: item.name.as_str().into(),
            subtitle: short(self.store.home(), &item.path).into(),
            tag: item.verdict.category.label(de).into(),
            size: if measured(item) {
                size(item.snapshot.bytes, de).into()
            } else {
                "—".into()
            },
            date: date(item.snapshot.modified, de, false).into(),
            status: item.verdict.category as i32,
            pickable: item.can_move(),
            selected: self.selected.contains(&id),
            icon: icon.cloned().unwrap_or_default(),
            custom_icon: icon.is_some(),
            initial: initial.into(),
            tint: (item.name.bytes().map(u32::from).sum::<u32>() % 6) as i32,
        }
    }

    fn selection(&self, ui: &Ui) {
        let total = self
            .selected
            .iter()
            .filter_map(|&id| self.findings.get(id))
            .map(|f| f.snapshot.bytes)
            .sum();
        ui.set_count(self.selected.len() as i32);
        ui.set_selected_size(size(total, ui.get_de()).into());
    }

    pub fn toggle(&mut self, ui: &Ui, id: i32) {
        if ui.get_scanning() || ui.get_busy() {
            return;
        }
        if id == -1 {
            self.selected.clear();
        } else if let Some(f) = self.findings.get(id as usize)
            && f.can_move()
            && !self.selected.insert(id as usize)
        {
            self.selected.remove(&(id as usize));
        }
        for i in 0..self.rows.row_count() {
            let Some(mut row) = self.rows.row_data(i) else {
                continue;
            };
            let on = self.selected.contains(&(row.id as usize));
            if row.selected != on {
                row.selected = on;
                self.rows.set_row_data(i, row);
            }
        }
        self.selection(ui);
    }

    fn results(&self, ui: &Ui, query: &str) -> Vec<Row> {
        let filter = ui.get_filter();
        let de = ui.get_de();
        let mut matching: Vec<_> = self
            .findings
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                (item.location == Location::Cache) == (ui.get_page() == 2)
                    && (filter == 0
                        || filter == item.verdict.category as i32 + 1
                        || (filter == 6 && item.can_move()))
                    && searchable(
                        query,
                        &[
                            &item.name,
                            &item.path.to_string_lossy(),
                            item.verdict.method.label(de),
                            item.verdict.category.label(de),
                        ],
                    )
            })
            .collect();
        match ui.get_sorting() {
            0 => matching.sort_by_key(|(_, f)| std::cmp::Reverse(f.snapshot.bytes)),
            1 => matching.sort_by_cached_key(|(_, f)| f.name.to_lowercase()),
            2 => matching.sort_by_key(|(_, f)| std::cmp::Reverse(f.snapshot.modified)),
            _ => matching.sort_by_key(|(_, f)| f.verdict.category),
        }
        ui.set_scope_size(
            size(
                matching
                    .iter()
                    .filter(|(_, f)| f.can_move())
                    .map(|(_, f)| f.snapshot.bytes)
                    .sum(),
                de,
            )
            .into(),
        );
        matching
            .into_iter()
            .map(|(i, _)| self.result_row(i, de))
            .collect()
    }

    pub fn refresh(&self, ui: &Ui) {
        self.selection(ui);
        let de = ui.get_de();
        let page = ui.get_page();
        let query = ui.get_query().trim().to_lowercase();
        let rows: Vec<_> = match page {
            1 | 2 => self.results(ui, &query),
            3 => self
                .packages
                .iter()
                .enumerate()
                .filter(|(_, pkg)| searchable(&query, &[pkg.name(), pkg.method().label(de)]))
                .map(|(i, pkg)| Row {
                    id: i as i32,
                    title: pkg.name().into(),
                    status: 1,
                    subtitle: format!(
                        "{}  ·  {}",
                        pkg.method().label(de),
                        tr(de, "Ungenutzte Abhängigkeit", "Unused dependency")
                    )
                    .into(),
                    ..Default::default()
                })
                .collect(),
            4 | 5 => {
                let trash = page == 4;
                let list = if trash { &self.trash } else { &self.events };
                list.iter()
                    .enumerate()
                    .filter_map(|(i, event)| {
                        let title = if trash {
                            Path::new(&event.target).file_name()?.to_str()?.to_owned()
                        } else {
                            label(event, de)
                        };
                        let subtitle = format!(
                            "{}  ·  {}",
                            date(event.time, de, true),
                            short(self.store.home(), Path::new(&event.target))
                        );
                        searchable(&query, &[&title, &subtitle, &event.target]).then(|| Row {
                            id: i as i32,
                            title: title.into(),
                            subtitle: subtitle.into(),
                            size: if event.action == Action::Package {
                                String::new()
                            } else {
                                size(event.bytes, de)
                            }
                            .into(),
                            status: if event.stage == Stage::Failed { 1 } else { 0 },
                            ..Default::default()
                        })
                    })
                    .collect()
            }
            6 => self
                .settings
                .exclusions
                .iter()
                .enumerate()
                .filter(|(_, p)| searchable(&query, &[&p.to_string_lossy()]))
                .map(|(i, p)| Row {
                    id: i as i32,
                    title: p
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .as_ref()
                        .into(),
                    subtitle: short(self.store.home(), p).into(),
                    status: 4,
                    ..Default::default()
                })
                .collect(),
            _ => vec![],
        };
        self.rows.set_vec(rows);
    }

    pub fn inspect(&self, ui: &Ui, id: usize) {
        let de = ui.get_de();
        if ui.get_busy() || ui.get_scanning() {
            return;
        }
        if matches!(ui.get_page(), 1 | 2) {
            let Some(f) = self.findings.get(id) else {
                return;
            };
            ui.set_item(self.result_row(id, de));
            ui.set_detail(f.path.to_string_lossy().as_ref().into());
            ui.set_confidence(format!("{} %", f.verdict.confidence).into());
            ui.set_method(f.verdict.method.label(de).into());
            ui.set_safety(
                match f.safety() {
                    Safety::Blocked => tr(de, "Entfernung gesperrt", "Removal blocked"),
                    Safety::CheckCache => tr(de, "Cache prüfen", "Review cache"),
                    Safety::CheckPersonalData => {
                        tr(de, "Nutzerdaten prüfen", "Review personal data")
                    }
                }
                .into(),
            );
            let mut reason = f.verdict.reason.text(de).to_owned();
            if f.location == Location::Cache && f.can_move() {
                reason.push_str(tr(
                    de,
                    " Den Cache nur bei geschlossener App verschieben.",
                    " Only move a cache when the app is closed.",
                ));
            }
            ui.set_reason(reason.into());
            ui.set_files(if measured(f) {
                f.snapshot.files.to_string().into()
            } else {
                "—".into()
            });
            ui.set_preview(if !measured(f) {
                tr(
                    de,
                    "Keine Vorschau für geschützte Inhalte.",
                    "No preview of protected contents.",
                )
                .into()
            } else if !f.snapshot.directory {
                let filename = f.path.file_name().unwrap().to_string_lossy();
                f.preview_text(self.store.home())
                    .filter(|text| !text.is_empty())
                    .map_or_else(
                        || filename.to_string(),
                        |text| format!("{filename}\n\n{text}"),
                    )
                    .into()
            } else if f.snapshot.preview.is_empty() {
                tr(de, "Keine regulären Einträge.", "No regular entries.").into()
            } else {
                f.snapshot.preview.join("\n").into()
            });
            ui.set_modal(1);
        } else if ui.get_page() == 5 {
            if let Some(event) = self.events.get(id) {
                ui.invoke_message(
                    label(event, de).into(),
                    format!(
                        "{}\n\n{}\n\n{}",
                        date(event.time, de, true),
                        event.target,
                        event.detail
                    )
                    .into(),
                );
            }
        } else if ui.get_page() == 6
            && let Some(entry) = self.settings.exclusions.iter().nth(id)
        {
            ui.invoke_message(
                tr(de, "Ausgeschlossener Pfad", "Excluded path").into(),
                entry.to_string_lossy().as_ref().into(),
            );
        }
    }

    pub fn configure(&mut self, ui: &Ui, settings: Settings) -> Result<()> {
        self.store.save(&settings)?;
        ui.set_de(settings.german);
        ui.set_night(settings.dark);
        self.settings = settings;
        self.overview(ui);
        self.refresh(ui);
        Ok(())
    }

    pub fn exclude(&mut self, ui: &Ui, id: usize) -> Result<()> {
        if ui.get_busy() || ui.get_scanning() {
            return Ok(());
        }
        let mut next = self.settings.clone();
        if ui.get_page() == 6 {
            if let Some(path) = self.settings.exclusions.iter().nth(id) {
                next.exclusions.remove(path);
            }
        } else if let Some(f) = self.findings.get(id) {
            next.exclusions.insert(f.path.clone());
        }
        self.store.save(&next)?;
        self.settings = next;
        self.findings
            .retain(|f| !cleantrace_core::excluded(&self.settings.exclusions, &f.path));
        self.selected.clear();
        ui.set_modal(0);
        self.overview(ui);
        self.refresh(ui);
        Ok(())
    }

    pub fn prompt(&mut self, ui: &Ui, id: usize) {
        if ui.get_busy() || ui.get_scanning() || ui.get_modal() != 0 {
            return;
        }
        let de = ui.get_de();
        let (title, list, plan) = match ui.get_page() {
            1 | 2 if !self.selected.is_empty() => {
                let items: Vec<_> = self
                    .selected
                    .iter()
                    .filter_map(|&i| self.findings.get(i))
                    .filter(|f| f.can_move())
                    .cloned()
                    .collect();
                if items.is_empty() {
                    return;
                }
                let list = items
                    .iter()
                    .map(|item| {
                        format!(
                            "{} · {}\n{}",
                            item.verdict.category.label(de),
                            size(item.snapshot.bytes, de),
                            item.path.display()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n");
                let title = format!(
                    "{} {}  ·  {}",
                    items.len(),
                    tr(de, "ausgewählt", "selected"),
                    ui.get_selected_size()
                );
                (title, list, Plan::Move(items))
            }
            3 if id < self.packages.len() => {
                let pkg = self.packages[id].clone();
                (
                    tr(de, "Paket wirklich entfernen?", "Remove package?").to_owned(),
                    format!("{}\n{}", pkg.name(), pkg.method().label(de)),
                    Plan::Package(pkg),
                )
            }
            4 if id < self.trash.len() => {
                let e = self.trash[id].clone();
                (
                    tr(de, "Eintrag wiederherstellen?", "Restore item?").to_owned(),
                    e.target.clone(),
                    Plan::Restore(e),
                )
            }
            _ => return,
        };
        self.plan = Some(plan);
        ui.set_confirmation(title.into());
        ui.set_confirm_list(list.into());
        ui.set_modal(2);
    }
}
