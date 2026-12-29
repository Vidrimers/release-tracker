#![cfg_attr(windows, windows_subsystem = "windows")]
mod core;
#[cfg(windows)]
mod tray;
mod ui_modals;

use eframe::egui;
use std::{
    path::PathBuf,
    process::Command,
    sync::mpsc,
    time::{Duration, Instant},
};

const PAGE_SIZE: usize = 20;

pub fn version() -> &'static str {
    include_str!("../VERSION").trim()
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates = [
        r"C:\Windows\Fonts\seguisym.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    for (idx, path) in candidates.iter().enumerate() {
        if let Ok(bytes) = std::fs::read(path) {
            let name = format!("sys_fallback_{idx}");
            fonts
                .font_data
                .insert(name.clone(), egui::FontData::from_owned(bytes));
            if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                list.push(name.clone());
            }
            if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                list.push(name);
            }
        }
    }
    ctx.set_fonts(fonts);
}

#[cfg(windows)]
fn apply_windows_taskbar_icon(title: &str) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTSIZE,
        LR_SHARED, WM_SETICON,
    };

    let wide_title: Vec<u16> = OsStr::new(title).encode_wide().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide_title.as_ptr());
        if hwnd.is_null() {
            return;
        }
        let hinst = GetModuleHandleW(std::ptr::null());
        let hicon_big = LoadImageW(
            hinst,
            1usize as *const u16,
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        );
        let hicon_small = LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, 16, 16, LR_SHARED);
        if !hicon_big.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, hicon_big as isize);
        }
        if !hicon_small.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, hicon_small as isize);
        }
    }
}

#[cfg(windows)]
fn bring_existing_window_to_front(title: &str) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    let wide_title: Vec<u16> = OsStr::new(title).encode_wide().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide_title.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        } else {
            ShowWindow(hwnd, SW_SHOW);
        }
        SetForegroundWindow(hwnd);
        true
    }
}

#[cfg(windows)]
fn own_window_wide_title() -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    OsStr::new(&format!("Release Tracker {}", version()))
        .encode_wide()
        .chain(Some(0))
        .collect()
}

/// Есть ли и видно ли окно приложения с нашим заголовком.
#[cfg(windows)]
fn own_window_visible() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IsWindowVisible};
    let wide = own_window_wide_title();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide.as_ptr());
        !hwnd.is_null() && IsWindowVisible(hwnd) != 0
    }
}

/// Показать или спрятать окно приложения (работает и из другого процесса).
#[cfg(windows)]
fn set_own_window_visible(visible: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SetForegroundWindow, ShowWindow, SwitchToThisWindow, SW_HIDE,
        SW_RESTORE, SW_SHOW,
    };
    let wide = own_window_wide_title();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide.as_ptr());
        if hwnd.is_null() {
            return;
        }
        if visible {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            } else {
                ShowWindow(hwnd, SW_SHOW);
            }
            // SetForegroundWindow из фонового процесса часто блокируется
            // Windows (foreground lock) — SwitchToThisWindow надёжнее поднимает окно.
            SwitchToThisWindow(hwnd, 1);
            SetForegroundWindow(hwnd);
        } else {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// Читает и удаляет флаг «выход из трея» (quit.pending).
/// Достоверен 10 секунд от момента записи.
#[cfg(windows)]
fn consume_quit_flag() -> bool {
    let path = core::dir().join("quit.pending");
    let Ok(s) = std::fs::read_to_string(&path) else {
        return false;
    };
    let _ = std::fs::remove_file(&path);
    let Ok(ms) = s.trim().parse::<u128>() else {
        return false;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    now.saturating_sub(ms) < 10_000
}

#[cfg(not(windows))]
fn own_window_visible() -> bool {
    true
}

#[cfg(not(windows))]
fn set_own_window_visible(_visible: bool) {}

#[cfg(not(windows))]
fn consume_quit_flag() -> bool {
    false
}

fn spawn_tray_process() -> Result<(), String> {
    std::env::current_exe()
        .and_then(|exe| Command::new(exe).arg("tray").spawn())
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Тумблер «скрыть/показать» для горячей клавиши. Выполняется прямо в потоке
/// клавиши: окно может быть скрыто, и цикл кадров может не проснуться сразу.
fn toggle_window_from_hotkey() {
    let cfg = core::load_config().unwrap_or_default();
    if own_window_visible() {
        if let Err(e) = spawn_tray_process() {
            let i18n = core::load_i18n();
            let msg = format!("{}: {e}", core::tr(&i18n, &cfg.lang, "err_tray"));
            core::append_logs(std::slice::from_ref(&msg));
        }
        set_own_window_visible(false);
    } else {
        set_own_window_visible(true);
        // В window-режиме открытому окну трей не нужен — гасим его.
        if cfg.mode != "tray" {
            let _ = std::net::TcpStream::connect(core::TRAY_ADDR);
        }
    }
}

/// Разбор «Ctrl+Shift+D» → (модификаторы RegisterHotKey, VK-код).
#[cfg(windows)]
fn parse_combo(s: &str) -> Option<(u32, u32)> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_SHIFT};
    let parts: Vec<&str> = s.split('+').collect();
    if parts.len() < 2 {
        return None;
    }
    let mut mods = 0u32;
    for p in &parts[..parts.len() - 1] {
        match *p {
            "Ctrl" => mods |= MOD_CONTROL,
            "Alt" => mods |= MOD_ALT,
            "Shift" => mods |= MOD_SHIFT,
            _ => return None,
        }
    }
    if mods == 0 {
        return None;
    }
    combo_vk(parts[parts.len() - 1]).map(|vk| (mods, vk))
}

/// Имя клавиши («A», «5», «F5») → VK-код Windows.
#[cfg(windows)]
fn combo_vk(name: &str) -> Option<u32> {
    let b = name.as_bytes();
    if b.len() == 1 {
        let c = b[0];
        if c.is_ascii_alphabetic() {
            return Some(c.to_ascii_uppercase() as u32);
        }
        if c.is_ascii_digit() {
            return Some(c as u32);
        }
    }
    if let Some(f) = name.strip_prefix('F') {
        if let Ok(n) = f.parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(0x70 + n - 1);
            }
        }
    }
    None
}

/// egui Key → имя сочетания («A», «0», «F5»), если клавиша поддерживается.
fn key_combo_name(key: eframe::egui::Key) -> Option<String> {
    let name = format!("{key:?}");
    if name.len() == 1 {
        let c = name.chars().next().unwrap();
        if c.is_ascii_alphabetic() {
            return Some(c.to_ascii_uppercase().to_string());
        }
        if c.is_ascii_digit() {
            return Some(c.to_string());
        }
    }
    if let Some(d) = name.strip_prefix("Num") {
        if d.len() == 1 {
            let c = d.chars().next().unwrap();
            if c.is_ascii_digit() {
                return Some(c.to_string());
            }
        }
    }
    if let Some(f) = name.strip_prefix('F') {
        if let Ok(n) = f.parse::<u8>() {
            if (1..=24).contains(&n) {
                return Some(format!("F{n}"));
            }
        }
    }
    None
}

/// Регистрирует глобальную горячую клавишу в отдельном потоке с циклом
/// сообщений. Возвращает (id потока, handle) для остановки.
#[cfg(windows)]
fn start_hotkey(
    combo: &str,
    ctx: &eframe::egui::Context,
    tx: &mpsc::Sender<HotkeyMsg>,
) -> Option<(u32, std::thread::JoinHandle<()>)> {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetMessageW, PeekMessageW, MSG, PM_NOREMOVE, WM_HOTKEY,
    };

    let (mods, vk) = match parse_combo(combo) {
        Some(x) => x,
        None => {
            let _ = tx.send(HotkeyMsg::Failed);
            return None;
        }
    };
    let tx = tx.clone();
    let ctx = ctx.clone();
    let (ready_tx, ready_rx) = mpsc::channel();
    let handle = std::thread::spawn(move || unsafe {
        // Очередь сообщений потока обязана существовать до PostThreadMessage.
        let mut msg: MSG = std::mem::zeroed();
        PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
        let tid = GetCurrentThreadId();
        if RegisterHotKey(std::ptr::null_mut(), 1, mods, vk) == 0 {
            let _ = tx.send(HotkeyMsg::Failed);
            let _ = ready_tx.send(None);
            return;
        }
        let _ = ready_tx.send(Some(tid));
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_HOTKEY {
                // Тумблер — сразу здесь, без ожидания кадра оконного цикла
                // (окно может быть скрыто и не просыпаться быстро).
                toggle_window_from_hotkey();
                ctx.request_repaint();
            }
        }
        UnregisterHotKey(std::ptr::null_mut(), 1);
    });
    let tid = ready_rx.recv().ok().flatten()?;
    Some((tid, handle))
}

#[cfg(windows)]
fn stop_hotkey_thread(tid: u32, handle: std::thread::JoinHandle<()>) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
    unsafe {
        PostThreadMessageW(tid, WM_QUIT, 0, 0);
    }
    let _ = handle.join();
}

#[cfg(not(windows))]
fn stop_hotkey_thread(_tid: u32, _handle: std::thread::JoinHandle<()>) {}

#[cfg(not(windows))]
fn start_hotkey(
    _combo: &str,
    _ctx: &eframe::egui::Context,
    _tx: &mpsc::Sender<HotkeyMsg>,
) -> Option<(u32, std::thread::JoinHandle<()>)> {
    None
}

fn apply(c: &core::Config, i18n: &core::I18nMap) -> Result<(), String> {
    if !cfg!(windows) {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.display();
    const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let run = |cmd: &str, args: &[&str]| {
        let mut p = Command::new(cmd);
        p.args(args);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut p, 0x0800_0000);
        p.output().map(|o| o.status.success()).unwrap_or(false)
    };
    run("schtasks", &["/delete", "/tn", "ReleaseTracker", "/f"]);
    run("reg", &["delete", RUN, "/v", "ReleaseTracker", "/f"]);
    let ok = match c.mode.as_str() {
        "scheduler" => {
            let hours = c.interval_hours.clamp(1, 23).to_string();
            let task = format!("\"{exe}\" check");
            run(
                "schtasks",
                &[
                    "/create",
                    "/tn",
                    "ReleaseTracker",
                    "/sc",
                    "hourly",
                    "/mo",
                    &hours,
                    "/tr",
                    &task,
                    "/f",
                ],
            )
        }
        "tray" => {
            let value = format!("\"{exe}\"");
            run("reg", &["add", RUN, "/v", "ReleaseTracker", "/d", &value, "/f"])
        }
        _ => true,
    };
    if ok {
        Ok(())
    } else {
        Err(core::tr(i18n, &c.lang, "err_autostart").into())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RepoFilter {
    All,
    NewOnly,
    ErrorsOnly,
}

pub enum DownloadMsg {
    Progress { done: u64, total: u64 },
    Done(String, String, Result<PathBuf, String>),
}

pub enum HotkeyMsg {
    Failed,
}

pub struct App {
    pub cfg: core::Config,
    pub i18n: core::I18nMap,
    pub state: core::State,
    pub log: Vec<String>,
    pub job: Option<mpsc::Receiver<Vec<String>>>,
    pub checking_url: Option<String>,
    pub next: Instant,
    pub name: String,
    pub url: String,
    pub search: String,
    filter: RepoFilter,
    pub page: usize,
    pub draft: Option<core::Config>,
    pub github: String,
    pub gitlab: String,
    pub loaded: Instant,
    pub last_win_size: [f32; 2],
    pub last_logs_width: f32,
    pub layout_dirty_since: Option<Instant>,
    pub editing: Option<(String, String, String)>,
    pub changelog_url: Option<String>,
    pub import_export_open: bool,
    pub mode_help_open: bool,
    pub import_buf: String,
    pub import_status: String,
    pub download_job: Option<mpsc::Receiver<DownloadMsg>>,
    pub downloading_asset: Option<(String, String)>,
    pub download_progress: Option<(u64, u64)>,
    pub last_download_status: Option<(String, String, Result<PathBuf, String>)>,
    pub hotkey_rx: mpsc::Receiver<HotkeyMsg>,
    pub hotkey_tx: mpsc::Sender<HotkeyMsg>,
    pub hotkey_task: Option<(u32, std::thread::JoinHandle<()>)>,
    pub hotkey_registered: Option<String>,
    pub hotkey_recording: bool,
    pub token_help_open: bool,
    pub settings_was_open: bool,
    pub hovered_repo_url: Option<String>,
    #[cfg(windows)]
    pub icon_applied: bool,
}

impl App {
    fn new(ctx: eframe::egui::Context) -> Self {
        let i18n = core::load_i18n();
        let (cfg, init_err) = match core::load_config() {
            Ok(c) => (c, None),
            Err(e) => (Default::default(), Some(e)),
        };
        if let Some(e) = init_err {
            core::append_logs(std::slice::from_ref(&e));
        }
        let log = core::load_logs();
        let delay = if cfg.check_on_start {
            0
        } else {
            cfg.interval_hours.max(1) * 3600
        };
        let win_w = cfg.window_width;
        let win_h = cfg.window_height;
        let logs_w = cfg.logs_width;
        let (hotkey_tx, hotkey_rx) = mpsc::channel();
        let hide_hotkey = cfg.hide_hotkey.clone();
        #[cfg(windows)]
        let hotkey_task = start_hotkey(&hide_hotkey, &ctx, &hotkey_tx);
        #[cfg(not(windows))]
        let hotkey_task: Option<(u32, std::thread::JoinHandle<()>)> = None;
        let hotkey_registered = hotkey_task.as_ref().map(|_| hide_hotkey);
        Self {
            next: Instant::now() + Duration::from_secs(delay),
            cfg,
            i18n,
            state: core::load_state(),
            log,
            job: None,
            checking_url: None,
            name: String::new(),
            url: String::new(),
            search: String::new(),
            filter: RepoFilter::All,
            page: 0,
            draft: None,
            github: String::new(),
            gitlab: String::new(),
            loaded: Instant::now(),
            last_win_size: [win_w, win_h],
            last_logs_width: logs_w,
            layout_dirty_since: None,
            editing: None,
            changelog_url: None,
            import_export_open: false,
            mode_help_open: false,
            import_buf: String::new(),
            import_status: String::new(),
            download_job: None,
            downloading_asset: None,
            download_progress: None,
            last_download_status: None,
            hotkey_rx,
            hotkey_tx,
            hotkey_task,
            hotkey_registered,
            hotkey_recording: false,
            token_help_open: false,
            settings_was_open: false,
            hovered_repo_url: None,
            #[cfg(windows)]
            icon_applied: false,
        }
    }

    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        let lang = self
            .draft
            .as_ref()
            .map(|d| d.lang.as_str())
            .unwrap_or(self.cfg.lang.as_str());
        core::tr(&self.i18n, lang, key)
    }

    pub fn push_info_log(&mut self, msg: String) {
        core::append_logs(std::slice::from_ref(&msg));
        self.log = core::load_logs();
    }

    /// Останавливает текущую регистрацию горячей клавиши (если была).
    fn stop_hotkey_now(&mut self) {
        if let Some((tid, handle)) = self.hotkey_task.take() {
            stop_hotkey_thread(tid, handle);
        }
        self.hotkey_registered = None;
    }

    /// Приводит регистрацию горячей клавиши к указанному сочетанию
    /// (идемпотентно: при совпадении — no-op).
    fn sync_hotkey(&mut self, combo: &str, ctx: &eframe::egui::Context) {
        if self.hotkey_registered.as_deref() == Some(combo) && self.hotkey_task.is_some() {
            return;
        }
        self.stop_hotkey_now();
        if let Some(task) = start_hotkey(combo, ctx, &self.hotkey_tx) {
            self.hotkey_task = Some(task);
            self.hotkey_registered = Some(combo.to_string());
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(core::check());
            ctx.request_repaint();
        });
        self.checking_url = None;
        self.job = Some(rx);
        self.next = Instant::now() + Duration::from_secs(self.cfg.interval_hours.max(1) * 3600);
    }

    fn start_single(&mut self, ctx: &egui::Context, target_url: String) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let url_clone = target_url.clone();
        std::thread::spawn(move || {
            let _ = tx.send(core::check_single(&url_clone));
            ctx.request_repaint();
        });
        self.checking_url = Some(target_url);
        self.job = Some(rx);
    }

    pub fn reload(&mut self) {
        match core::load_config() {
            Ok(c) => self.cfg = c,
            Err(e) => self.push_info_log(e),
        }
        self.state = core::load_state();
        self.log = core::load_logs();
        self.loaded = Instant::now();
    }

    pub fn save_settings(&mut self, draft: &core::Config) -> Result<(), String> {
        let mut c = core::load_config()?;
        c.lang = draft.lang.clone();
        c.mode = draft.mode.clone();
        c.interval_hours = draft.interval_hours;
        c.check_on_start = draft.check_on_start;
        c.include_prereleases = draft.include_prereleases;
        c.skip_error_repos = draft.skip_error_repos;
        c.hide_hotkey = draft.hide_hotkey.clone();
        c.close_to_tray = draft.close_to_tray;
        c.minimize_to_tray = draft.minimize_to_tray;
        c.clear_logs_on_exit = draft.clear_logs_on_exit;
        c.token_source = draft.token_source.clone();
        c.ask_download_dir = draft.ask_download_dir;
        c.download_dir = draft.download_dir.trim().to_string();
        core::save_config(&c)?;
        for (key, value) in [
            ("GITHUB_TOKEN", &mut self.github),
            ("GITLAB_TOKEN", &mut self.gitlab),
        ] {
            if !value.trim().is_empty() {
                core::set_token(key, value)?;
                value.clear();
            }
        }
        apply(&c, &self.i18n)?;
        self.next = Instant::now() + Duration::from_secs(c.interval_hours.max(1) * 3600);
        self.cfg = c;
        Ok(())
    }

    fn flush_layout_if_needed(&mut self, force: bool) {
        if let Some(since) = self.layout_dirty_since {
            if force || since.elapsed() >= Duration::from_millis(800) {
                core::save_layout(
                    self.last_win_size[0],
                    self.last_win_size[1],
                    self.last_logs_width,
                );
                self.layout_dirty_since = None;
            }
        }
    }

    fn window_buttons(&mut self, ctx: &egui::Context) {
        if !cfg!(windows) {
            return;
        }
        let (close, minimized) = ctx.input(|i| {
            (
                i.viewport().close_requested(),
                i.viewport().minimized == Some(true),
            )
        });
        // Флаг «выход из трея»: закрываемся насовсем, минуя уход в трей.
        let quit_pending = close && consume_quit_flag();
        if close {
            self.flush_layout_if_needed(true);
            if self.cfg.clear_logs_on_exit && !self.cfg.close_to_tray {
                core::clear_logs();
            }
        }
        // Скрытое окно обрабатывает только запрос настоящего закрытия.
        if !own_window_visible() && !quit_pending {
            return;
        }
        let by_close = close && self.cfg.close_to_tray && !quit_pending;
        let by_minimize = minimized && self.cfg.minimize_to_tray && !quit_pending;
        if !by_close && !by_minimize {
            if close && !quit_pending {
                if self.cfg.mode != "tray" {
                    // Финальное закрытие в window-режиме: гасим и трей, если он остался.
                    let _ = std::net::TcpStream::connect(core::TRAY_ADDR);
                } else {
                    // Режим tray: крестик прячет окно, приложение живёт в фоне.
                    let _ = spawn_tray_process();
                    set_own_window_visible(false);
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
            }
            return;
        }
        // Уход в трей (крестик с «в трей» или минус): иконка + скрытие окна.
        // Процесс остаётся живым — на нём держится горячая клавиша.
        if let Err(e) = spawn_tray_process() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.push_info_log(format!("{}: {e}", self.t("err_tray")));
            return;
        }
        set_own_window_visible(false);
        if by_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
    }

    fn sort_label<'a>(&'a self, sort_by: &str) -> &'a str {
        match sort_by {
            "added_desc" => self.t("sort_added_desc"),
            "name" => self.t("sort_name"),
            "status_ok" => self.t("sort_status_ok"),
            "status_err" => self.t("sort_status_err"),
            "source" => self.t("sort_source"),
            "release_newest" => self.t("sort_release_newest"),
            _ => self.t("sort_added_asc"),
        }
    }

    fn status_rank_ok_first(status: &str) -> u8 {
        match status {
            "new" => 0,
            "ok" => 1,
            "pending" => 2,
            "empty" => 3,
            "error" => 4,
            _ => 5,
        }
    }

    fn status_rank_err_first(status: &str) -> u8 {
        match status {
            "error" => 0,
            "empty" => 1,
            "new" => 2,
            "pending" => 3,
            "ok" => 4,
            _ => 5,
        }
    }

    fn filtered_sorted_indices(&self) -> Vec<usize> {
        let q = self.search.trim().to_lowercase();
        let mut items: Vec<usize> = self
            .cfg
            .repos
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                let st = core::effective_status(self.state.get(&r.url));
                let pass_filter = match self.filter {
                    RepoFilter::All => true,
                    RepoFilter::NewOnly => st == "new",
                    RepoFilter::ErrorsOnly => st == "error" || st == "empty",
                };
                if !pass_filter {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                core::display_repo_name(&r.name, &r.url).to_lowercase().contains(&q)
                    || r.url.to_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();

        match self.cfg.sort_by.as_str() {
            "added_desc" => items.reverse(),
            "name" => items.sort_by(|&a, &b| {
                core::display_repo_name(&self.cfg.repos[a].name, &self.cfg.repos[a].url)
                    .to_lowercase()
                    .cmp(
                        &core::display_repo_name(&self.cfg.repos[b].name, &self.cfg.repos[b].url)
                            .to_lowercase(),
                    )
            }),
            "status_ok" => items.sort_by(|&a, &b| {
                let ra = &self.cfg.repos[a];
                let rb = &self.cfg.repos[b];
                let sa = Self::status_rank_ok_first(core::effective_status(self.state.get(&ra.url)));
                let sb = Self::status_rank_ok_first(core::effective_status(self.state.get(&rb.url)));
                sa.cmp(&sb)
                    .then_with(|| {
                        core::display_repo_name(&ra.name, &ra.url)
                            .to_lowercase()
                            .cmp(&core::display_repo_name(&rb.name, &rb.url).to_lowercase())
                    })
            }),
            "status_err" => items.sort_by(|&a, &b| {
                let ra = &self.cfg.repos[a];
                let rb = &self.cfg.repos[b];
                let sa =
                    Self::status_rank_err_first(core::effective_status(self.state.get(&ra.url)));
                let sb =
                    Self::status_rank_err_first(core::effective_status(self.state.get(&rb.url)));
                sa.cmp(&sb)
                    .then_with(|| {
                        core::display_repo_name(&ra.name, &ra.url)
                            .to_lowercase()
                            .cmp(&core::display_repo_name(&rb.name, &rb.url).to_lowercase())
                    })
            }),
            "source" => items.sort_by(|&a, &b| {
                let ra = &self.cfg.repos[a];
                let rb = &self.cfg.repos[b];
                let la = core::source_label(&ra.url).to_lowercase();
                let lb = core::source_label(&rb.url).to_lowercase();
                la.cmp(&lb)
                    .then_with(|| {
                        core::display_repo_name(&ra.name, &ra.url)
                            .to_lowercase()
                            .cmp(&core::display_repo_name(&rb.name, &rb.url).to_lowercase())
                    })
            }),
            "release_newest" => items.sort_by(|&a, &b| {
                let ra = &self.cfg.repos[a];
                let rb = &self.cfg.repos[b];
                let ta = self
                    .state
                    .get(&ra.url)
                    .and_then(|r| core::parse_published_ts(&r.published_at));
                let tb = self
                    .state
                    .get(&rb.url)
                    .and_then(|r| core::parse_published_ts(&r.published_at));
                match (ta, tb) {
                    (Some(x), Some(y)) => y.cmp(&x),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => core::display_repo_name(&ra.name, &ra.url)
                        .to_lowercase()
                        .cmp(&core::display_repo_name(&rb.name, &rb.url).to_lowercase()),
                }
            }),
            _ => {}
        }
        items
    }

    fn has_any_new(&self) -> bool {
        self.cfg
            .repos
            .iter()
            .any(|r| core::effective_status(self.state.get(&r.url)) == "new")
    }
}

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush_layout_if_needed(true);
        if self.cfg.clear_logs_on_exit {
            core::clear_logs();
        }
    }

    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        #[cfg(windows)]
        if !self.icon_applied {
            apply_windows_taskbar_icon(&format!("Release Tracker {}", version()));
            self.icon_applied = true;
        }

        if let Some(rect) = ctx.input(|i| i.viewport().inner_rect) {
            let w = rect.width();
            let h = rect.height();
            if w >= 480.0
                && h >= 300.0
                && ((w - self.last_win_size[0]).abs() > 1.0
                    || (h - self.last_win_size[1]).abs() > 1.0)
            {
                self.last_win_size = [w, h];
                self.layout_dirty_since = Some(Instant::now());
            }
        }

        if let Some(lines) = self.job.as_ref().and_then(|j| j.try_recv().ok()) {
            self.log = lines;
            self.job = None;
            self.checking_url = None;
            self.reload();
        }
        if let Some(rx) = self.download_job.take() {
            let mut finished = None;
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    DownloadMsg::Progress { done, total } => {
                        self.download_progress = Some((done, total));
                    }
                    DownloadMsg::Done(repo_url, fname, res) => {
                        finished = Some((repo_url, fname, res));
                        break;
                    }
                }
            }
            if let Some((repo_url, fname, res)) = finished {
                self.downloading_asset = None;
                self.last_download_status = Some((repo_url, fname, res));
                self.download_progress = None;
            } else {
                self.download_job = Some(rx);
            }
        }
        while let Ok(HotkeyMsg::Failed) = self.hotkey_rx.try_recv() {
            let m = self.t("hotkey_register_failed").to_string();
            self.push_info_log(m);
        }
        if self.job.is_none() && Instant::now() >= self.next {
            self.start(ctx);
        }
        if self.loaded.elapsed() >= Duration::from_secs(30) {
            self.reload();
        }
        self.flush_layout_if_needed(false);
        ctx.request_repaint_after(Duration::from_secs(30));

        self.settings(ctx);
        self.mode_help_window(ctx);
        self.token_help_window(ctx);
        self.edit_window(ctx);
        self.changelog_window(ctx);
        self.import_export_window(ctx);
        self.window_buttons(ctx);

        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let check_label = self.t("check_now");
                if ui
                    .add_enabled(self.job.is_none(), egui::Button::new(check_label))
                    .clicked()
                {
                    self.start(ctx);
                }
                if self.job.is_some() {
                    ui.spinner();
                }
                if ui.button(self.t("settings")).clicked() {
                    self.draft = Some(self.cfg.clone());
                }
                if ui.button(self.t("import_export")).clicked() {
                    self.import_export_open = true;
                    self.import_status.clear();
                }
                if self.has_any_new() && ui.button(self.t("mark_all_read")).clicked() {
                    core::clear_all_new_flags();
                    self.reload();
                }
                let never = self.t("never");
                let last = self
                    .state
                    .get("last_check")
                    .map_or(never, |r| r.tag.as_str());
                ui.label(format!("{}: {last}", self.t("last_check")));
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let name_hint = self.t("name_hint").to_string();
                let url_hint = self.t("url_hint").to_string();
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .hint_text(name_hint)
                        .desired_width(170.0),
                );
                let add_label = core::source_label(&self.url);
                if !add_label.is_empty() {
                    ui.label(egui::RichText::new(format!("({add_label})")).weak());
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.url)
                        .hint_text(url_hint)
                        .desired_width(370.0),
                );
                if ui.button(self.t("add")).clicked() {
                    match core::add(&self.name, &self.url) {
                        Ok(()) => {
                            self.name.clear();
                            self.url.clear();
                            self.reload();
                            let total_pages = self.cfg.repos.len().div_ceil(PAGE_SIZE).max(1);
                            self.page = total_pages - 1;
                        }
                        Err(e) => self.push_info_log(e),
                    }
                }
            });
            ui.add_space(4.0);
        });

        self.download_bottom_panel(ctx);

        let max_logs_w = (ctx.screen_rect().width() - 320.0).max(200.0);
        let log_skip_marker = self.t("log_skipped_errors").to_string();
        let log_err_marker = self.t("log_error").to_string();
        let log_new_marker = self.t("log_new_release").to_string();
        let logs_resp = egui::SidePanel::right("logs_panel")
            .resizable(true)
            .default_width(self.cfg.logs_width)
            .min_width(200.0)
            .max_width(max_logs_w)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.heading(self.t("logs_header"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(self.t("clear_logs")).clicked() {
                            core::clear_logs();
                            self.log.clear();
                        }
                    });
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("logs_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // Сверху свежие: рисуем в обратном порядке.
                        for line in self.log.iter().rev() {
                            // Порядок важен: строка пропуска содержит «ошибк...» как подстроку.
                            let color = if line.contains(&log_skip_marker) {
                                Some(egui::Color32::from_rgb(245, 165, 36))
                            } else if line.contains(&log_err_marker) {
                                Some(egui::Color32::from_rgb(235, 87, 87))
                            } else if line.contains(&log_new_marker) {
                                Some(egui::Color32::from_rgb(76, 195, 102))
                            } else {
                                None
                            };

                            // Штамп "[дд.мм.гггг чч:мм:сс]" — бейджем с фоном,
                            // как у версии в списке репозиториев.
                            let stamp_msg = if line.starts_with('[') {
                                line.split_once(']')
                                    .map(|(head, tail)| (format!("{head}]"), tail))
                            } else {
                                None
                            };

                            match stamp_msg {
                                Some((stamp, msg)) => {
                                    // Обычный horizontal + явный .wrap(): без него
                                    // egui по умолчанию даёт Extend (нет переноса) в
                                    // горизонтальной раскладке — текст занимал бы
                                    // натуральную ширину, и строка «бейдж + текст»
                                    // растягивала панель под контент.
                                    ui.horizontal(|ui| {
                                        egui::Frame::none()
                                            .fill(ui.visuals().widgets.inactive.bg_fill)
                                            .rounding(4.0)
                                            .inner_margin(egui::Margin::symmetric(4.0, 1.0))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    egui::RichText::new(&stamp)
                                                        .color(egui::Color32::GRAY),
                                                );
                                            });
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(msg).color(
                                                    color.unwrap_or_else(|| {
                                                        ui.visuals().text_color()
                                                    }),
                                                ),
                                            )
                                            .wrap(),
                                        );
                                    });
                                }
                                None => match color {
                                    Some(color) => {
                                        ui.label(egui::RichText::new(line).color(color));
                                    }
                                    None => {
                                        ui.label(line);
                                    }
                                },
                            }
                        }
                    });
            });

        let current_logs_w = logs_resp.response.rect.width();
        if current_logs_w >= 150.0 && (current_logs_w - self.last_logs_width).abs() > 1.0 {
            self.last_logs_width = current_logs_w;
            self.layout_dirty_since = Some(Instant::now());
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            let ordered_indices = self.filtered_sorted_indices();
            let filtered_total = ordered_indices.len();
            let total_all = self.cfg.repos.len();
            let total_pages = filtered_total.div_ceil(PAGE_SIZE).max(1);
            if self.page >= total_pages {
                self.page = total_pages - 1;
            }

            let cur_sort = self.cfg.sort_by.clone();
            let cur_sort_label = self.sort_label(&cur_sort).to_string();
            let sort_options = [
                ("added_asc", self.t("sort_added_asc").to_string()),
                ("added_desc", self.t("sort_added_desc").to_string()),
                ("name", self.t("sort_name").to_string()),
                ("status_ok", self.t("sort_status_ok").to_string()),
                ("status_err", self.t("sort_status_err").to_string()),
                ("source", self.t("sort_source").to_string()),
                ("release_newest", self.t("sort_release_newest").to_string()),
            ];
            let mut selected_sort = cur_sort.clone();
            let page_str = self.t("page").to_string();
            let of_str = self.t("of").to_string();
            let repos_hdr = self.t("repos_header").to_string();

            ui.horizontal(|ui| {
                if filtered_total == total_all {
                    ui.heading(format!("{repos_hdr} ({total_all})"));
                } else {
                    ui.heading(format!("{repos_hdr} ({filtered_total}/{total_all})"));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if filtered_total > PAGE_SIZE {
                        if ui
                            .add_enabled(self.page + 1 < total_pages, egui::Button::new("➡"))
                            .clicked()
                        {
                            self.page += 1;
                        }
                        ui.label(format!(
                            "{page_str} {} {of_str} {total_pages}",
                            self.page + 1
                        ));
                        if ui
                            .add_enabled(self.page > 0, egui::Button::new("⬅"))
                            .clicked()
                        {
                            self.page -= 1;
                        }
                    }

                    egui::ComboBox::from_id_salt("repo_sort_combo")
                        .selected_text(cur_sort_label)
                        .width(195.0)
                        .show_ui(ui, |ui| {
                            for (key, label) in &sort_options {
                                ui.selectable_value(&mut selected_sort, (*key).to_string(), label);
                            }
                        });
                });
            });

            if selected_sort != cur_sort {
                self.cfg.sort_by = selected_sort.clone();
                self.page = 0;
                core::save_sort_by(&selected_sort);
            }

            let filter_all_lbl = self.t("filter_all").to_string();
            let filter_new_lbl = self.t("filter_new").to_string();
            let filter_err_lbl = self.t("filter_errors").to_string();
            let search_hint = self.t("search_hint").to_string();

            ui.horizontal(|ui| {
                let prev_search = self.search.clone();
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text(&search_hint)
                        .desired_width(180.0),
                );
                if !self.search.is_empty() && ui.small_button("✕").clicked() {
                    self.search.clear();
                }
                if self.search != prev_search {
                    self.page = 0;
                }

                let prev_filter = self.filter;
                ui.selectable_value(&mut self.filter, RepoFilter::All, &filter_all_lbl);
                ui.selectable_value(&mut self.filter, RepoFilter::NewOnly, &filter_new_lbl);
                ui.selectable_value(&mut self.filter, RepoFilter::ErrorsOnly, &filter_err_lbl);
                if self.filter != prev_filter {
                    self.page = 0;
                }
            });
            ui.separator();

            let start = self.page * PAGE_SIZE;
            let end = (start + PAGE_SIZE).min(filtered_total);
            let page_slice: Vec<usize> = ordered_indices[start..end].to_vec();

            let del_label = self.t("delete").to_string();
            let check_one_hint = self.t("check_one_hint").to_string();
            let edit_hint = self.t("edit_hint").to_string();
            let st_pending = self.t("status_pending").to_string();
            let st_ok = self.t("status_ok").to_string();
            let st_new = self.t("status_new").to_string();
            let st_empty = self.t("status_empty").to_string();
            let st_error = self.t("status_error").to_string();
            let released_hint = self.t("released_at_hint").to_string();
            let pre_badge = self.t("prerelease_badge").to_string();
            let open_browser_hint = self.t("open_in_browser").to_string();
            let release_hint = self.t("open_release_hint").to_string();
            let lang = self.cfg.lang.clone();

            egui::ScrollArea::vertical()
                .id_salt("repos_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut remove_url: Option<String> = None;
                    let mut single_check_url: Option<String> = None;
                    let mut edit_target: Option<(String, String)> = None;
                    let mut open_changelog: Option<String> = None;
                    let mut next_hovered: Option<String> = None;
                    let any_job_running = self.job.is_some();

                    for idx in page_slice {
                        let r = &self.cfg.repos[idx];
                        let rel_opt = self.state.get(&r.url);
                        let is_hovered = self.hovered_repo_url.as_deref() == Some(r.url.as_str());

                        let row_resp = ui.horizontal(|ui| {
                            let globe = ui
                                .add(
                                    egui::Label::new(egui::RichText::new("🌐").weak())
                                        .sense(egui::Sense::click()),
                                )
                                .on_hover_text(&open_browser_hint);
                            if globe.clicked() {
                                globe.ctx.open_url(egui::OpenUrl {
                                    url: r.url.clone(),
                                    new_tab: false,
                                });
                            }
                            ui.hyperlink_to(
                                core::display_repo_name(&r.name, &r.url),
                                &r.url,
                            );

                            if let Some(rel) = rel_opt {
                                if !rel.tag.is_empty() {
                                    let tag_btn = ui.add(
                                        egui::Button::new(format!("📦 {}", rel.tag))
                                            .small()
                                            .rounding(6.0),
                                    );
                                    if tag_btn.on_hover_text(&release_hint).clicked() {
                                        open_changelog = Some(r.url.clone());
                                        if rel.status == "new" {
                                            core::clear_new_flag(&r.url);
                                        }
                                    }
                                    if rel.is_prerelease {
                                        ui.label(
                                            egui::RichText::new(format!("[{pre_badge}]"))
                                                .color(egui::Color32::from_rgb(245, 165, 36)),
                                        );
                                    }
                                    if let Some((ago, exact)) =
                                        core::format_release_age(&rel.published_at, &lang)
                                    {
                                        ui.label(
                                            egui::RichText::new(format!("({ago})"))
                                                .color(egui::Color32::GRAY),
                                        )
                                        .on_hover_text(format!("{released_hint}: {exact}"));
                                    }
                                }
                            }

                            let is_this_checking =
                                self.checking_url.as_deref() == Some(r.url.as_str());

                            if is_this_checking {
                                ui.spinner();
                            } else if is_hovered {
                                if ui
                                    .add_enabled(!any_job_running, egui::Button::new("🔄").small())
                                    .on_hover_text(&check_one_hint)
                                    .clicked()
                                {
                                    single_check_url = Some(r.url.clone());
                                }
                                if ui
                                    .small_button("✏")
                                    .on_hover_text(&edit_hint)
                                    .clicked()
                                {
                                    edit_target = Some((r.url.clone(), r.name.clone()));
                                }
                                if ui.small_button(&del_label).clicked() {
                                    remove_url = Some(r.url.clone());
                                }
                            }

                            let status_code = core::effective_status(rel_opt);
                            let checked_at =
                                rel_opt.map(|rel| rel.checked_at.as_str()).unwrap_or("");
                            let err_text = rel_opt.map(|rel| rel.error.as_str()).unwrap_or("");

                            let (badge_text, color) = match status_code {
                                "new" => (
                                    format!("★ {st_new}"),
                                    egui::Color32::from_rgb(80, 220, 120),
                                ),
                                "ok" => (
                                    format!("✓ {st_ok}"),
                                    egui::Color32::from_rgb(76, 195, 102),
                                ),
                                "empty" => (
                                    format!("Ø {st_empty}"),
                                    egui::Color32::from_rgb(235, 185, 65),
                                ),
                                "error" => (
                                    format!("✕ {st_error}"),
                                    egui::Color32::from_rgb(235, 87, 87),
                                ),
                                _ => (format!("⏳ {st_pending}"), egui::Color32::GRAY),
                            };

                            let full_badge = if checked_at.is_empty() {
                                badge_text
                            } else {
                                format!("{badge_text} · {checked_at}")
                            };

                            let lbl = ui.label(egui::RichText::new(full_badge).color(color));
                            if !err_text.is_empty() {
                                lbl.on_hover_text(err_text);
                            }
                        });

                        let row_rect = row_resp.response.rect;
                        let pointer_in_row = ui
                            .input(|i| i.pointer.hover_pos())
                            .map(|pos| row_rect.contains(pos))
                            .unwrap_or(false);
                        if pointer_in_row || row_resp.response.hovered() {
                            next_hovered = Some(r.url.clone());
                        }
                    }

                    self.hovered_repo_url = next_hovered;

                    if let Some(url) = open_changelog {
                        self.changelog_url = Some(url);
                        self.state = core::load_state();
                    }

                    if let Some((old_u, old_n)) = edit_target {
                        self.editing = Some((old_u.clone(), old_n, old_u));
                    }

                    if let Some(url) = single_check_url {
                        self.start_single(ctx, url);
                    }

                    if let Some(url) = remove_url {
                        let result = core::load_config().and_then(|mut c| {
                            c.repos.retain(|r| r.url != url);
                            core::save_config(&c)
                        });
                        match result {
                            Ok(()) => self.reload(),
                            Err(e) => self.push_info_log(e),
                        }
                    }
                });
        });
    }
}

fn gui(hidden: bool) -> Result<(), String> {
    let title = format!("Release Tracker {}", version());
    let cfg = core::load_config().unwrap_or_default();
    #[cfg(windows)]
    if bring_existing_window_to_front(&title) {
        // Окно уже есть (возможно, скрыто) — показали его. В window-режиме
        // значок в трее живёт только пока приложение скрыто.
        if cfg.mode != "tray" {
            let _ = std::net::TcpStream::connect(core::TRAY_ADDR);
        }
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_visible(!hidden)
            .with_inner_size([cfg.window_width, cfg.window_height])
            .with_min_inner_size([560.0, 340.0])
            .with_icon(egui::IconData {
                rgba: include_bytes!("../icon64.rgba").to_vec(),
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };
    eframe::run_native(
        &title,
        options,
        Box::new(|cc| {
            setup_fonts(&cc.egui_ctx);
            Ok(Box::new(App::new(cc.egui_ctx.clone())))
        }),
    )
    .map_err(|e| e.to_string())
}

fn main() {
    let i18n = core::load_i18n();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["check"] => {
            core::check();
            Ok(())
        }
        ["add", name, url] => core::add(name, url),
        ["apply"] => core::load_config().and_then(|c| apply(&c, &i18n)),
        ["gui"] => gui(false),
        ["gui", "hidden"] => gui(true),
        #[cfg(windows)]
        ["tray"] => tray::run(false),
        _ => match core::load_config() {
            #[cfg(windows)]
            Ok(c) if c.mode == "tray" => tray::run(true),
            _ => gui(false),
        },
    };
    if result.is_err() {
        std::process::exit(1);
    }
}
