slint::include_modules!();
use slint::{ComponentHandle, Image};

fn disk_chart(used: i32, dark: bool) -> Image {
    let light = if dark { "#38675f" } else { "#a9e7da" };
    let teal = if dark { "#34c6b0" } else { "#008e7c" };
    let fraction = used.clamp(1, 99) as f32 * std::f32::consts::PI;
    let rest = 314.1593 - fraction;
    Image::load_from_svg_data(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120" viewBox="0 0 120 120">
    <g transform="rotate(-90 60 60)" fill="none" stroke-width="13">
      <circle cx="60" cy="60" r="50" stroke="{teal}" stroke-dasharray="{} 400"/>
      <circle cx="60" cy="60" r="50" stroke="{light}" stroke-dasharray="{} 400" stroke-dashoffset="-{fraction}"/>
    </g></svg>"#,fraction-2.,rest-2.).as_bytes()).unwrap_or_default()
}

mod view;
mod work;
use cleantrace_storage::Store;
use std::{cell::RefCell, rc::Rc, sync::atomic::Ordering};
use view::State;

fn connect(window: &AppWindow, store: Store) -> anyhow::Result<()> {
    let ui = window.global::<Ui>();
    let state = Rc::new(RefCell::new(State::new(store, &ui)?));
    macro_rules! bind {
        ($name:ident, |$app:ident, $data:ident, $ui:ident $(, $arg:ident)*| $body:expr) => {{
            let weak = window.as_weak();
            let $data = state.clone();
            ui.$name(move |$($arg),*| {
                let Some($app) = weak.upgrade() else {return;};
                let $ui = $app.global::<Ui>();
                $body
            });
        }};
    }
    ui.on_message({
        let weak = window.as_weak();
        move |title, text| {
            if let Some(app) = weak.upgrade() {
                let ui = app.global::<Ui>();
                ui.set_confirmation(title);
                ui.set_confirm_list(text);
                ui.set_modal(3);
            }
        }
    });
    bind!(on_navigate, |app, s, ui, page| s.borrow_mut().go(&ui, page));
    bind!(on_scan, |app, s, _ui| work::scan(&app, &s));
    bind!(on_refresh, |app, s, ui| s.borrow().refresh(&ui));
    bind!(on_toggle, |app, s, ui, id| s.borrow_mut().toggle(&ui, id));
    bind!(on_prompt, |app, s, ui, id| s
        .borrow_mut()
        .prompt(&ui, id as usize));
    bind!(on_confirm, |app, s, _ui| work::confirm(&app, &s));
    bind!(on_inspect, |app, s, ui, id| {
        if matches!(ui.get_page(), 3 | 4) {
            s.borrow_mut().prompt(&ui, id as usize);
        } else {
            s.borrow().inspect(&ui, id as usize);
        }
    });
    bind!(on_exclude, |app, s, ui, id| {
        if let Err(e) = s.borrow_mut().exclude(&ui, id as usize) {
            work::error(&ui, e);
        }
    });
    bind!(on_open, |app, s, ui, id| {
        if let Err(e) = work::open(&app, &s, id as usize) {
            work::error(&ui, e);
        }
    });
    bind!(on_theme, |app, s, ui| {
        let mut next = s.borrow().settings.clone();
        next.dark = !next.dark;
        if let Err(e) = s.borrow_mut().configure(&ui, next) {
            work::error(&ui, e);
        }
    });
    bind!(on_language, |app, s, ui| {
        let mut next = s.borrow().settings.clone();
        next.german = !next.german;
        if let Err(e) = s.borrow_mut().configure(&ui, next) {
            work::error(&ui, e);
        }
    });
    let weak = window.as_weak();
    window.window().on_close_requested(move || {
        if weak
            .upgrade()
            .is_some_and(|app| app.global::<Ui>().get_busy())
        {
            return slint::CloseRequestResponse::KeepWindowShown;
        }
        state.borrow().cancel.store(true, Ordering::Relaxed);
        slint::CloseRequestResponse::HideWindow
    });
    Ok(())
}

fn main() -> anyhow::Result<()> {
    anyhow::ensure!(
        !rustix::process::geteuid().is_root(),
        "TrashSweeper must run as a regular user."
    );
    let home = std::env::var_os("HOME").ok_or_else(|| anyhow::anyhow!("HOME is unset"))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let _guard = runtime.enter();
    let window = AppWindow::new()?;
    slint::set_xdg_app_id("trashsweeper")?;
    connect(&window, Store::new(home))?;
    window.run()?;
    Ok(())
}

#[cfg(test)]
mod screenshots;
