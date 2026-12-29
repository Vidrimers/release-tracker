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
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
};

/// Просит открытое окно приложения закрыться и ждёт (до ~2 с), пока оно
/// исчезнет. Порт трея удерживается до завершения, чтобы окно при закрытии
/// не подняло новый трей-процесс.
fn close_gui_window() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};
    let title = format!("Release Tracker {}", crate::version());
    let wide: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide.as_ptr());
        if hwnd.is_null() {
            return;
        }
        let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(50));
            if FindWindowW(std::ptr::null(), wide.as_ptr()).is_null() {
                break;
            }
        }
    }
}

pub fn run(may_check_on_start: bool) -> Result<(), String> {
    let Ok(listener) = std::net::TcpListener::bind(crate::core::TRAY_ADDR) else {
        return Ok(());
    };
    let _ = listener.set_nonblocking(true);
    let i18n = crate::core::load_i18n();
    let cfg = crate::core::load_config().unwrap_or_default();
    let t = |k: &'static str| crate::core::tr(&i18n, &cfg.lang, k);

    // В режиме трей поднимаем скрытое окно-процесс: оно держит глобальную
    // горячую клавишу, пока приложение «в фоне».
    if cfg.mode == "tray" {
        if let Ok(exe) = std::env::current_exe() {
            let _ = Command::new(exe).args(["gui", "hidden"]).spawn();
        }
    }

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

    let spawn_gui = || {
        if let Ok(exe) = std::env::current_exe() {
            let _ = Command::new(exe).arg("gui").spawn();
        }
    };

    event_loop.run(move |event, _, flow| {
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
                    // Меню — только по правой кнопке; левая открывает окно.
                    .with_menu_on_left_click(false)
                    .build()
                    .ok();
            }
        }
        // Команда «завершиться» от окна (порт одновременно служит
        // защитой от двойного запуска трей-процесса).
        if let Ok((_sock, _)) = listener.accept() {
            tray.take();
            *flow = ControlFlow::Exit;
        }
        let mut now = false;
        while let Ok(e) = MenuEvent::receiver().try_recv() {
            if &e.id == check.id() {
                now = true;
            } else if &e.id == open.id() {
                spawn_gui();
            } else if &e.id == quit.id() {
                // Флаг: окно должно закрыться насовсем, а не «спрятаться».
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let _ = std::fs::write(crate::core::dir().join("quit.pending"), now.to_string());
                close_gui_window();
                tray.take();
                *flow = ControlFlow::Exit;
            }
        }
        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                spawn_gui();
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
