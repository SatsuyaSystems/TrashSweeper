use super::*;
use slint::{
    Model,
    platform::{
        EventLoopProxy, Platform, PlatformError, WindowAdapter,
        software_renderer::MinimalSoftwareWindow,
    },
};
use std::{
    fs,
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

type Callback = Box<dyn FnOnce() + Send>;
struct Proxy(mpsc::Sender<Callback>);
impl EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        Ok(())
    }
    fn invoke_from_event_loop(&self, event: Callback) -> Result<(), slint::EventLoopError> {
        self.0.send(event).unwrap();
        Ok(())
    }
}
struct Headless(Rc<MinimalSoftwareWindow>, mpsc::Sender<Callback>);
impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(Proxy(self.1.clone())))
    }
}

#[test]
fn preview_and_cleanup_flow() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let _guard = runtime.enter();
    let adapter = MinimalSoftwareWindow::new(Default::default());
    let (sender, events) = mpsc::channel::<Callback>();
    slint::platform::set_platform(Box::new(Headless(adapter.clone(), sender))).unwrap();
    let app = AppWindow::new().unwrap();
    let ui = app.global::<Ui>();
    let tmp = tempfile::tempdir().unwrap();
    for dir in [
        ".cache/Firefox",
        ".cache/Temp A",
        ".cache/Temp B",
        ".cache/thumbs",
        ".config/Code",
        ".config/Signal",
        ".config/Nova Editor",
        ".var/app/com.example.OldNotes",
        ".local/share/Steam",
        ".config/inkscape",
        ".config/Slack",
        ".config/Blender",
        ".config/discord",
        ".config/org.videolan.VLC",
        ".local/state/reader",
    ] {
        let path = tmp.path().join(dir);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("index.dat"), vec![2; 19800]).unwrap();
        fs::create_dir(path.join("storage")).unwrap();
    }
    connect(&app, Store::new(tmp.path())).unwrap();
    ui.set_de(true);
    ui.set_capacity("512 GB".into());
    ui.set_used("183,2 GB".into());
    ui.set_free("328,8 GB".into());
    ui.set_percent(36);
    ui.set_chart(disk_chart(36, false));
    app.show().unwrap();
    let snapshot = |label: &str, w: u32, h: u32| {
        adapter.set_size(slint::PhysicalSize::new(w, h));
        slint::platform::update_timers_and_animations();
        let pixels = app.window().take_snapshot().unwrap();
        assert_eq!((pixels.width(), pixels.height()), (w, h));
        if let Some(output) = std::env::var_os("TRASHSWEEPER_PREVIEWS") {
            let path = std::path::Path::new(&output).join(format!("{label}.png"));
            let mut png = png::Encoder::new(std::fs::File::create(path).unwrap(), w, h);
            png.set_color(png::ColorType::Rgba);
            png.set_depth(png::BitDepth::Eight);
            png.write_header()
                .unwrap()
                .write_image_data(pixels.as_bytes())
                .unwrap();
        }
    };
    let wait = || {
        let until = Instant::now() + Duration::from_secs(30);
        while ui.get_scanning() || ui.get_busy() {
            if let Ok(callback) = events.recv_timeout(Duration::from_millis(100)) {
                callback();
            }
            slint::platform::update_timers_and_animations();
            assert!(Instant::now() < until, "event loop timeout");
        }
    };
    let click = |x, y| {
        use slint::platform::{PointerEventButton, WindowEvent};
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        app.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        app.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        app.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
    };
    snapshot("overview", 1136, 790);
    ui.set_de(false);
    ui.set_used("183.2 GB".into());
    ui.set_free("328.8 GB".into());
    snapshot("overview-en", 1136, 790);
    ui.set_night(true);
    ui.set_chart(disk_chart(36, true));
    snapshot("compact", 760, 670);
    ui.set_de(true);
    ui.set_night(false);
    adapter.set_size(slint::PhysicalSize::new(1136, 790));
    click(380., 266.);
    assert!(ui.get_scanning());
    snapshot("scan", 1136, 790);
    wait();
    assert!(ui.get_scanned(), "{}", ui.get_confirm_list());
    assert_eq!(ui.get_modal(), 0);
    snapshot("complete", 1136, 790);
    click(115., 218.);
    assert_eq!(ui.get_page(), 1);
    assert_eq!(ui.get_count(), 0);
    snapshot("leftovers", 1136, 790);
    click(115., 268.);
    assert_eq!(ui.get_page(), 2);
    assert_eq!(ui.get_rows().row_count(), 4);
    ui.set_filter(6);
    ui.set_sorting(1);
    ui.invoke_refresh();
    assert_eq!(ui.get_rows().row_count(), 4);
    assert_eq!(ui.get_rows().row_data(0).unwrap().title, "Firefox");
    ui.set_filter(0);
    ui.set_query("TEMP".into());
    ui.invoke_refresh();
    assert_eq!(ui.get_rows().row_count(), 2);
    let id = ui.get_rows().row_data(0).unwrap().id;
    click(464., 235.);
    assert_eq!(ui.get_modal(), 1);
    snapshot("details", 1136, 790);
    ui.set_modal(0);
    click(295., 235.);
    assert_eq!(ui.get_count(), 1);
    assert!(ui.get_rows().row_data(0).unwrap().selected);
    assert_eq!(ui.get_rows().row_data(0).unwrap().id, id);
    ui.invoke_toggle(ui.get_rows().row_data(1).unwrap().id);
    assert_eq!(ui.get_count(), 2);
    ui.set_query("".into());
    ui.invoke_refresh();
    snapshot("cache", 760, 670);
    click(654., 615.);
    assert_eq!(ui.get_modal(), 2);
    assert!(tmp.path().join(".cache/Temp A").is_dir());
    snapshot("confirm", 1136, 790);
    click(749., 550.);
    wait();
    assert!(
        !tmp.path().join(".cache/Temp A").exists(),
        "{}",
        ui.get_confirm_list()
    );
    ui.invoke_navigate(4);
    assert_eq!(ui.get_rows().row_count(), 2);
    snapshot("trash", 1136, 790);
    ui.invoke_prompt(0);
    ui.invoke_confirm();
    wait();
    assert_eq!(ui.get_rows().row_count(), 1);
    ui.set_modal(0);
    ui.invoke_navigate(5);
    assert_eq!(ui.get_rows().row_count(), 3);
    snapshot("history", 1136, 790);
    ui.invoke_navigate(2);
    ui.invoke_exclude(ui.get_rows().row_data(0).unwrap().id);
    ui.invoke_navigate(6);
    assert_eq!(ui.get_rows().row_count(), 1);
    ui.invoke_theme();
    ui.invoke_language();
    snapshot("settings", 1136, 790);
    ui.invoke_navigate(3);
    snapshot("packages", 760, 670);
}
