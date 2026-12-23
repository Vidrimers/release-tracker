#![cfg_attr(windows, windows_subsystem = "windows")]
mod core;
#[cfg(windows)]
mod tray;
mod ui_modals;

use eframe::egui;
use std::{
    cmp::Ordering,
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
        ("win_segoe_sym", r"C:\Windows\Fonts\seguisym.ttf"),
        ("win_segoe_ui", r"C:\Windows\Fonts\segoeui.ttf"),
    ];
    for (name, path) in candidates {
        if let Ok(data) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_owned(), egui::FontData::from_owned(data));
            if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                list.push(name.to_owned());
            }
            if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                list.push(name.to_owned());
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
pub enum RepoFilter {
    All,
    NewOnly,
    ErrorsOnly,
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
    pub filter: RepoFilter,
    pub page: usize,
    pub draft: Option<core::Config>,
    pub mode_help_open: bool,
    pub editing: Option<(String, String, String)>,
    pub changelog_url: Option<String>,
    pub import_export_open: bool,
    pub import_buf: String,
    pub import_status: String,
    pub download_job: Option<mpsc::Receiver<(String, String, Result<PathBuf, String>)>>,
    pub downloading_asset: Option<(String, String)>,
    pub last_download_status: Option<(String, String, Result<PathBuf, String>)>,
    pub github: String,
    pub gitlab: String,
    pub loaded: Instant,
    pub hidden: bool,
    pub exit_cleaned: bool,
    pub last_win_size: [f32; 2],
    pub last_logs_width: f32,
    pub layout_dirty_since: Option<Instant>,
    #[cfg(windows)]
    pub icon_applied: bool,
}

impl App {
    pub fn new() -> Self {
        let i18n = core::load_i18n();
        let (cfg, init_err) = match core::load_config() {
            Ok(c) => (c, None),
            Err(e) => (Default::default(), Some(e)),
        };
        let mut log = core::load_logs();
        if let Some(e) = init_err {
            log.push(e);
        }
        let delay = if cfg.check_on_start {
            0
        } else {
            cfg.interval_hours.max(1) * 3600
        };
        let last_win_size = [cfg.window_width, cfg.window_height];
        let last_logs_width = cfg.logs_width;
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
            mode_help_open: false,
            editing: None,
            changelog_url: None,
            import_export_open: false,
            import_buf: String::new(),
            import_status: String::new(),
            download_job: None,
            downloading_asset: None,
            last_download_status: None,
            github: String::new(),
            gitlab: String::new(),
            loaded: Instant::now(),
            hidden: false,
            exit_cleaned: false,
            last_win_size,
            last_logs_width,
            layout_dirty_since: None,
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
        core::append_logs(&[msg]);
        self.log = core::load_logs();
    }

    pub fn start(&mut self, ctx: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.checking_url = None;
        std::thread::spawn(move || {
            let _ = tx.send(core::check());
            ctx.request_repaint();
        });
        self.job = Some(rx);
        self.next = Instant::now() + Duration::from_secs(self.cfg.interval_hours.max(1) * 3600);
    }

    pub fn start_single(&mut self, ctx: &egui::Context, url: String) {
        if self.job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let url_clone = url.clone();
        self.checking_url = Some(url);
        std::thread::spawn(move || {
            let _ = tx.send(core::check_single(&url_clone));
            ctx.request_repaint();
        });
        self.job = Some(rx);
    }

    pub fn reload(&mut self) {
        match core::load_config() {
            Ok(c) => {
                self.cfg.repos = c.repos;
                self.cfg.lang = c.lang;
                self.cfg.mode = c.mode;
                self.cfg.interval_hours = c.interval_hours;
                self.cfg.include_prereleases = c.include_prereleases;
                self.cfg.check_on_start = c.check_on_start;
                self.cfg.close_to_tray = c.close_to_tray;
                self.cfg.minimize_to_tray = c.minimize_to_tray;
                self.cfg.token_source = c.token_source;
                self.cfg.sort_by = c.sort_by;
                self.cfg.ask_download_dir = c.ask_download_dir;
                self.cfg.download_dir = c.download_dir;
                self.cfg.clear_logs_on_exit = c.clear_logs_on_exit;
            }
            Err(e) => self.log.push(e),
        }
        self.state = core::load_state();
        self.loaded = Instant::now();
    }

    pub fn save_settings(&mut self, draft: &core::Config) -> Result<(), String> {
        let mut c = core::load_config()?;
        c.lang = draft.lang.clone();
        c.mode = draft.mode.clone();
        c.interval_hours = draft.interval_hours;
        c.check_on_start = draft.check_on_start;
        c.include_prereleases = draft.include_prereleases;
        c.close_to_tray = draft.close_to_tray;
        c.minimize_to_tray = draft.minimize_to_tray;
        c.token_source = draft.token_source.clone();
        c.ask_download_dir = draft.ask_download_dir;
        c.download_dir = draft.download_dir.trim().to_string();
        c.clear_logs_on_exit = draft.clear_logs_on_exit;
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

    fn flush_layout(&mut self) {
        if self.layout_dirty_since.take().is_some() {
            core::save_layout(
                self.last_win_size[0],
                self.last_win_size[1],
                self.last_logs_width,
            );
        }
    }

    fn handle_exit_cleanup(&mut self) {
        if self.exit_cleaned {
            return;
        }
        self.exit_cleaned = true;
        self.flush_layout();
        if self.cfg.clear_logs_on_exit {
            core::clear_logs();
            self.log.clear();
        }
    }

    fn window_buttons(&mut self, ctx: &egui::Context) {
        if !cfg!(windows) || self.hidden {
            return;
        }
        let (close, minimized) = ctx.input(|i| {
            (
                i.viewport().close_requested(),
                i.viewport().minimized == Some(true),
            )
        });
        if close {
            self.flush_layout();
        }
        let by_close = close && self.cfg.close_to_tray;
        let by_minimize = minimized && self.cfg.minimize_to_tray;
        if !by_close && !by_minimize {
            if close {
                self.handle_exit_cleanup();
            }
            return;
        }
        self.flush_layout();
        match std::env::current_exe().and_then(|exe| Command::new(exe).arg("tray").spawn()) {
            Ok(_) => {
                self.hidden = true;
                if by_minimize {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Err(e) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.push_info_log(format!("{}: {e}", self.t("err_tray")));
            }
        }
    }

    fn sort_label_for<'a>(&'a self, key: &str) -> &'a str {
        match key {
            "added_desc" => self.t("sort_added_desc"),
            "name" => self.t("sort_name"),
            "status_ok" => self.t("sort_status_ok"),
            "status_err" => self.t("sort_status_err"),
            "source" => self.t("sort_source"),
            "release_newest" => self.t("sort_release_newest"),
            _ => self.t("sort_added_asc"),
        }
    }

    fn status_rank_ok(status: &str) -> u8 {
        match status {
            "new" => 0,
            "ok" => 1,
            "pending" => 2,
            "empty" => 3,
            "error" => 4,
            _ => 5,
        }
    }

    fn status_rank_err(status: &str) -> u8 {
        match status {
            "error" => 0,
            "empty" => 1,
            "new" => 2,
            "pending" => 3,
            "ok" => 4,
            _ => 5,
        }
    }

    fn ordered_repo_indices(&self) -> Vec<usize> {
        let query = self.search.trim().to_lowercase();
        let mut items: Vec<usize> = self
            .cfg
            .repos
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                if !query.is_empty()
                    && !r.name.to_lowercase().contains(&query)
                    && !r.url.to_lowercase().contains(&query)
                {
                    return false;
                }
                let st = core::effective_status(self.state.get(&r.url));
                match self.filter {
                    RepoFilter::All => true,
                    RepoFilter::NewOnly => st == "new",
                    RepoFilter::ErrorsOnly => st == "error" || st == "empty",
                }
            })
            .map(|(idx, _)| idx)
            .collect();

        match self.cfg.sort_by.as_str() {
            "added_desc" => items.reverse(),
            "name" => items.sort_by(|&ia, &ib| {
                self.cfg.repos[ia]
                    .name
                    .to_lowercase()
                    .cmp(&self.cfg.repos[ib].name.to_lowercase())
            }),
            "status_ok" => items.sort_by(|&ia, &ib| {
                let ra = &self.cfg.repos[ia];
                let rb = &self.cfg.repos[ib];
                let sa = Self::status_rank_ok(core::effective_status(self.state.get(&ra.url)));
                let sb = Self::status_rank_ok(core::effective_status(self.state.get(&rb.url)));
                sa.cmp(&sb)
                    .then_with(|| ra.name.to_lowercase().cmp(&rb.name.to_lowercase()))
            }),
            "status_err" => items.sort_by(|&ia, &ib| {
                let ra = &self.cfg.repos[ia];
                let rb = &self.cfg.repos[ib];
                let sa = Self::status_rank_err(core::effective_status(self.state.get(&ra.url)));
                let sb = Self::status_rank_err(core::effective_status(self.state.get(&rb.url)));
                sa.cmp(&sb)
                    .then_with(|| ra.name.to_lowercase().cmp(&rb.name.to_lowercase()))
            }),
            "source" => items.sort_by(|&ia, &ib| {
                let ra = &self.cfg.repos[ia];
                let rb = &self.cfg.repos[ib];
                let src_a = core::source_label(&ra.url).to_lowercase();
                let src_b = core::source_label(&rb.url).to_lowercase();
                src_a
                    .cmp(&src_b)
                    .then_with(|| ra.name.to_lowercase().cmp(&rb.name.to_lowercase()))
            }),
            "release_newest" => items.sort_by(|&ia, &ib| {
                let ra = &self.cfg.repos[ia];
                let rb = &self.cfg.repos[ib];
                let ta = self
                    .state
                    .get(&ra.url)
                    .and_then(|r| core::parse_published_ts(&r.published_at));
                let tb = self
                    .state
                    .get(&rb.url)
                    .and_then(|r| core::parse_published_ts(&r.published_at));
                match (ta, tb) {
                    (Some(a), Some(b)) => b.cmp(&a),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => ra.name.to_lowercase().cmp(&rb.name.to_lowercase()),
                }
            }),
            _ => {}
        }
        items
    }
}

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if !self.hidden {
            self.handle_exit_cleanup();
        } else {
            self.flush_layout();
        }
    }

    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        #[cfg(windows)]
        if !self.icon_applied {
            apply_windows_taskbar_icon(&format!("Release Tracker {}", version()));
            self.icon_applied = true;
        }

        let screen_rect = ctx.screen_rect();
        if screen_rect.width() > 100.0 && screen_rect.height() > 100.0 {
            let cur_w = screen_rect.width().round();
            let cur_h = screen_rect.height().round();
            if (cur_w - self.last_win_size[0]).abs() >= 2.0
                || (cur_h - self.last_win_size[1]).abs() >= 2.0
            {
                self.last_win_size = [cur_w, cur_h];
                self.layout_dirty_since = Some(Instant::now());
            }
        }
        if let Some(dirty_at) = self.layout_dirty_since {
            if dirty_at.elapsed() >= Duration::from_millis(800) {
                self.flush_layout();
            }
        }

        if let Some(lines) = self.job.as_ref().and_then(|j| j.try_recv().ok()) {
            self.log = lines;
            self.job = None;
            self.checking_url = None;
            self.reload();
        }
        if let Some((repo_url, fname, res)) =
            self.download_job.as_ref().and_then(|j| j.try_recv().ok())
        {
            self.download_job = None;
            self.downloading_asset = None;
            self.last_download_status = Some((repo_url, fname, res));
        }
        if self.job.is_none() && Instant::now() >= self.next {
            self.start(ctx);
        }
        if self.loaded.elapsed() >= Duration::from_secs(30) {
            self.reload();
        }
        ctx.request_repaint_after(Duration::from_secs(30));

        self.settings(ctx);
        self.mode_help_window(ctx);
        self.edit_window(ctx);
        self.changelog_window(ctx);
        self.import_export_window(ctx);
        self.window_buttons(ctx);

        let has_any_new = self
            .state
            .iter()
            .any(|(k, v)| k != "last_check" && v.status == "new");

        // Верхняя панель управления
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
                    self.import_status.clear();
                    self.import_export_open = true;
                }
                if has_any_new && ui.button(self.t("mark_all_read")).clicked() {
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
                        .desired_width(180.0),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.url)
                        .hint_text(url_hint)
                        .desired_width(380.0),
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

        // Правая колонка: логи
        let max_logs_w = (screen_rect.width() - 340.0).max(200.0);
        let logs_resp = egui::SidePanel::right("logs_panel")
            .resizable(true)
            .default_width(self.last_logs_width.clamp(200.0, max_logs_w))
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
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for line in &self.log {
                            ui.label(line);
                        }
                    });
            });

        let cur_logs_w = logs_resp.response.rect.width().round();
        if cur_logs_w >= 200.0 && (cur_logs_w - self.last_logs_width).abs() >= 2.0 {
            self.last_logs_width = cur_logs_w;
            self.layout_dirty_since = Some(Instant::now());
        }

        // Левая колонка: репозитории с пагинацией, поиском, фильтрами и сортировкой
        egui::CentralPanel::default().show(ctx, |ui| {
            let ordered_indices = self.ordered_repo_indices();
            let filtered_total = ordered_indices.len();
            let total_all = self.cfg.repos.len();
            let total_pages = filtered_total.div_ceil(PAGE_SIZE).max(1);
            if self.page >= total_pages {
                self.page = total_pages - 1;
            }

            let header_text = if filtered_total == total_all {
                format!("{} ({total_all})", self.t("repos_header"))
            } else {
                format!("{} ({filtered_total}/{total_all})", self.t("repos_header"))
            };
            let sort_label = self.t("sort_label").to_string();
            let sort_opts = [
                ("added_asc", self.t("sort_added_asc").to_string()),
                ("added_desc", self.t("sort_added_desc").to_string()),
                ("name", self.t("sort_name").to_string()),
                ("status_ok", self.t("sort_status_ok").to_string()),
                ("status_err", self.t("sort_status_err").to_string()),
                ("source", self.t("sort_source").to_string()),
                ("release_newest", self.t("sort_release_newest").to_string()),
            ];
            let mut selected_sort = self.cfg.sort_by.clone();
            let selected_sort_text = self.sort_label_for(&selected_sort).to_string();
            let page_text = format!(
                "{} {} {} {}",
                self.t("page"),
                self.page + 1,
                self.t("of"),
                total_pages
            );
            let mut next_page = self.page;

            ui.horizontal(|ui| {
                ui.heading(header_text);
                ui.add_space(6.0);
                egui::ComboBox::from_id_salt("repos_sort_combo")
                    .selected_text(selected_sort_text)
                    .width(195.0)
                    .show_ui(ui, |ui| {
                        for (key, label) in &sort_opts {
                            ui.selectable_value(&mut selected_sort, key.to_string(), label);
                        }
                    })
                    .response
                    .on_hover_text(sort_label);

                if filtered_total > PAGE_SIZE {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(next_page + 1 < total_pages, egui::Button::new("➡"))
                            .clicked()
                        {
                            next_page += 1;
                        }
                        ui.label(page_text);
                        if ui
                            .add_enabled(next_page > 0, egui::Button::new("⬅"))
                            .clicked()
                        {
                            next_page -= 1;
                        }
                    });
                }
            });

            self.page = next_page;
            if selected_sort != self.cfg.sort_by {
                self.cfg.sort_by = selected_sort.clone();
                self.page = 0;
                core::save_sort_by(&selected_sort);
            }

            // Поиск и быстрые фильтры
            let prev_search = self.search.clone();
            let search_hint = self.t("search_hint").to_string();
            let f_all = self.t("filter_all").to_string();
            let f_new = self.t("filter_new").to_string();
            let f_err = self.t("filter_errors").to_string();
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text(search_hint)
                        .desired_width(170.0),
                );
                if !self.search.is_empty() && ui.small_button("✕").clicked() {
                    self.search.clear();
                }
                if ui
                    .selectable_label(self.filter == RepoFilter::All, f_all)
                    .clicked()
                {
                    self.filter = RepoFilter::All;
                    self.page = 0;
                }
                if ui
                    .selectable_label(self.filter == RepoFilter::NewOnly, f_new)
                    .clicked()
                {
                    self.filter = RepoFilter::NewOnly;
                    self.page = 0;
                }
                if ui
                    .selectable_label(self.filter == RepoFilter::ErrorsOnly, f_err)
                    .clicked()
                {
                    self.filter = RepoFilter::ErrorsOnly;
                    self.page = 0;
                }
            });
            if self.search != prev_search {
                self.page = 0;
            }
            ui.separator();

            let start = self.page * PAGE_SIZE;
            let end = (start + PAGE_SIZE).min(filtered_total);
            let page_indices: Vec<usize> = ordered_indices[start..end].to_vec();

            let del_label = self.t("delete").to_string();
            let edit_hint = self.t("edit_hint").to_string();
            let check_one_hint = self.t("check_one_hint").to_string();
            let st_pending = self.t("status_pending").to_string();
            let st_ok = self.t("status_ok").to_string();
            let st_new = self.t("status_new").to_string();
            let st_empty = self.t("status_empty").to_string();
            let st_error = self.t("status_error").to_string();
            let released_hint_prefix = self.t("released_at_hint").to_string();
            let pre_badge_label = self.t("prerelease_badge").to_string();
            let lang = self.cfg.lang.clone();

            egui::ScrollArea::vertical()
                .id_salt("repos_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut remove_url: Option<String> = None;
                    let mut single_check_url: Option<String> = None;
                    let mut edit_target: Option<(String, String, String)> = None;
                    let mut open_changelog_for: Option<String> = None;
                    let is_busy = self.job.is_some();

                    for idx in page_indices {
                        let r_name = self.cfg.repos[idx].name.clone();
                        let r_url = self.cfg.repos[idx].url.clone();
                        let rel_opt = self.state.get(&r_url).cloned();

                        ui.horizontal(|ui| {
                            ui.hyperlink_to(&r_name, &r_url);

                            if let Some(ref rel) = rel_opt {
                                if !rel.tag.is_empty() {
                                    let is_new = rel.status == "new";
                                    let tag_text = if is_new {
                                        egui::RichText::new(&rel.tag)
                                            .strong()
                                            .color(egui::Color32::from_rgb(76, 195, 102))
                                    } else {
                                        egui::RichText::new(&rel.tag)
                                    };
                                    let link_resp = ui.link(tag_text);
                                    if link_resp.clicked() {
                                        if is_new {
                                            core::clear_new_flag(&r_url);
                                            if let Some(st_mut) = self.state.get_mut(&r_url) {
                                                st_mut.status = "ok".into();
                                            }
                                        }
                                        open_changelog_for = Some(r_url.clone());
                                    }

                                    if rel.is_prerelease {
                                        ui.label(
                                            egui::RichText::new(format!("[{pre_badge_label}]"))
                                                .color(egui::Color32::from_rgb(245, 165, 36)),
                                        );
                                    }

                                    if let Some((ago, exact_dt)) =
                                        core::format_release_age(&rel.published_at, &lang)
                                    {
                                        ui.label(
                                            egui::RichText::new(format!("({ago})"))
                                                .color(egui::Color32::GRAY),
                                        )
                                        .on_hover_text(format!(
                                            "{released_hint_prefix}: {exact_dt}"
                                        ));
                                    }
                                }
                            }

                            let is_this_checking =
                                self.checking_url.as_deref() == Some(r_url.as_str());
                            if is_this_checking {
                                ui.spinner();
                            } else if ui
                                .add_enabled(!is_busy, egui::Button::new("🔄").small())
                                .on_hover_text(&check_one_hint)
                                .clicked()
                            {
                                single_check_url = Some(r_url.clone());
                            }

                            if ui
                                .add_enabled(!is_busy, egui::Button::new("✏").small())
                                .on_hover_text(&edit_hint)
                                .clicked()
                            {
                                edit_target = Some((r_url.clone(), r_name.clone(), r_url.clone()));
                            }

                            if ui.small_button(&del_label).clicked() {
                                remove_url = Some(r_url.clone());
                            }

                            let (badge_text, badge_color, tooltip) = match rel_opt.as_ref() {
                                None => (
                                    format!("⏳ {st_pending}"),
                                    egui::Color32::GRAY,
                                    String::new(),
                                ),
                                Some(rel) => {
                                    let st = if rel.status.is_empty() {
                                        if rel.tag.is_empty() {
                                            "pending"
                                        } else {
                                            "ok"
                                        }
                                    } else {
                                        rel.status.as_str()
                                    };
                                    let time_suffix = if rel.checked_at.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" · {}", rel.checked_at)
                                    };
                                    match st {
                                        "new" => (
                                            format!("★ {st_new}{time_suffix}"),
                                            egui::Color32::from_rgb(76, 195, 102),
                                            String::new(),
                                        ),
                                        "ok" => (
                                            format!("✓ {st_ok}{time_suffix}"),
                                            egui::Color32::from_rgb(106, 180, 125),
                                            String::new(),
                                        ),
                                        "empty" => (
                                            format!("Ø {st_empty}{time_suffix}"),
                                            egui::Color32::from_rgb(235, 185, 65),
                                            rel.error.clone(),
                                        ),
                                        "error" => (
                                            format!("✕ {st_error}{time_suffix}"),
                                            egui::Color32::from_rgb(235, 87, 87),
                                            rel.error.clone(),
                                        ),
                                        _ => (
                                            format!("⏳ {st_pending}"),
                                            egui::Color32::GRAY,
                                            String::new(),
                                        ),
                                    }
                                }
                            };

                            let lbl = ui.label(egui::RichText::new(badge_text).color(badge_color));
                            if !tooltip.is_empty() {
                                lbl.on_hover_text(tooltip);
                            }
                        });
                    }

                    if let Some(url) = open_changelog_for {
                        self.changelog_url = Some(url);
                    }
                    if let Some(target) = edit_target {
                        self.editing = Some(target);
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

fn gui() -> Result<(), String> {
    let title = format!("Release Tracker {}", version());
    #[cfg(windows)]
    if bring_existing_window_to_front(&title) {
        return Ok(());
    }

    let cfg = core::load_config().unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([cfg.window_width, cfg.window_height])
            .with_min_inner_size([560.0, 320.0])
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
            Ok(Box::new(App::new()))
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
        ["gui"] => gui(),
        #[cfg(windows)]
        ["tray"] => tray::run(false),
        _ => match core::load_config() {
            #[cfg(windows)]
            Ok(c) if c.mode == "tray" => tray::run(true),
            _ => gui(),
        },
    };
    if result.is_err() {
        std::process::exit(1);
    }
}
