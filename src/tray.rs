//! Фоновый режим без окна: значок в трее и проверка по таймеру
use std::{
    process::Command,
    thread,
    time::{Duration, Instant},
};
use tao::{
    event::{Event, StartCause},
    event_loop::{ControlFlow, EventLoop},
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    Icon, TrayIconBuilder,
};

pub fn run(may_check_on_start: bool) -> Result<(), String> {
    let Ok(_single) = std::net::TcpListener::bind("127.0.0.1:47653") else {
        return Ok(());
    };
    let i18n = crate::core::load_i18n();
    let cfg = crate::core::load_config().unwrap_or_default();
    let t = |k: &'static str| crate::core::tr(&i18n, &cfg.lang, k);

    let event_loop = EventLoop::new();
    let menu = Menu::new();
    let check = MenuItem::new(t("check_now"), true, None);
    let open = MenuItem::new(t("tray_open"), true, None);
    let quit = MenuItem::new(t("tray_quit"), true, None);
    menu.append_items(&[&check, &open, &quit])
        .map_err(|e| e.to_string())?;

    let mut tray = None;
    let on_start = may_check_on_start && cfg.check_on_start;
    let mut last: Option<Instant> = (!on_start).then(Instant::now);
    let mut job: Option<thread::JoinHandle<Vec<String>>> = None;

    event_loop.run(move |event, _, flow| {
        let _ = &_single;
        *flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(500));
        if matches!(event, Event::NewEvents(StartCause::Init)) {
            let icon = Icon::from_resource(1, None)
                .or_else(|_| Icon::from_rgba(include_bytes!("../icon64.rgba").to_vec(), 64, 64))
                .ok();
            if let Some(icon) = icon {
                tray = TrayIconBuilder::new()
                    .with_tooltip(format!("Release Tracker {}", crate::version()))
                    .with_icon(icon)
                    .with_menu(Box::new(menu.clone()))
                    .build()
                    .ok();
            }
        }
        let mut now = false;
        while let Ok(e) = MenuEvent::receiver().try_recv() {
            if &e.id == check.id() {
                now = true;
            } else if &e.id == open.id() {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = Command::new(exe).arg("gui").spawn();
                }
            } else if &e.id == quit.id() {
                tray.take();
                *flow = ControlFlow::Exit;
            }
        }
        let hours = crate::core::load_config()
            .map(|c| c.interval_hours.max(1))
            .unwrap_or(6);
        let due = last.map_or(true, |t| t.elapsed() >= Duration::from_secs(hours * 3600));
        if (now || due) && job.as_ref().map_or(true, |j| j.is_finished()) {
            last = Some(Instant::now());
            job = Some(thread::spawn(crate::core::check));
        }
    })
}
