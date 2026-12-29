use crate::{core, key_combo_name, App, DownloadMsg};
use eframe::egui;
use std::{path::PathBuf, sync::mpsc};

fn strip_mirror_assets_footer(body: &str) -> &str {
    if let Some((head, _)) = body.split_once("\n---\n**Assets on GitHub**") {
        return head.trim_end();
    }
    if let Some((head, _)) = body.split_once("**Assets on GitHub**") {
        return head.trim_end();
    }
    body
}

fn render_inline_markdown(ui: &mut egui::Ui, text: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let mut rest = text;
        while !rest.is_empty() {
            let next_bold = rest.find("**");
            let next_code = rest.find('`');
            let next_link = rest.find('[');

            let earliest = [
                next_bold.map(|i| (i, 0u8)),
                next_code.map(|i| (i, 1u8)),
                next_link.map(|i| (i, 2u8)),
            ]
            .into_iter()
            .flatten()
            .min_by_key(|&(i, _)| i);

            let Some((pos, kind)) = earliest else {
                ui.label(rest);
                break;
            };

            if pos > 0 {
                ui.label(&rest[..pos]);
                rest = &rest[pos..];
            }

            match kind {
                0 => {
                    let after = &rest[2..];
                    if let Some(end) = after.find("**") {
                        let inner = &after[..end];
                        if !inner.is_empty() {
                            ui.label(egui::RichText::new(inner).strong());
                        }
                        rest = &after[end + 2..];
                    } else {
                        ui.label("**");
                        rest = after;
                    }
                }
                1 => {
                    let after = &rest[1..];
                    if let Some(end) = after.find('`') {
                        let inner = &after[..end];
                        if !inner.is_empty() {
                            ui.label(
                                egui::RichText::new(inner)
                                    .monospace()
                                    .background_color(egui::Color32::from_gray(42)),
                            );
                        }
                        rest = &after[end + 1..];
                    } else {
                        ui.label("`");
                        rest = after;
                    }
                }
                _ => {
                    let after = &rest[1..];
                    if let Some(mid) = after.find("](") {
                        let label = &after[..mid];
                        let after_mid = &after[mid + 2..];
                        if let Some(end) = after_mid.find(')') {
                            let url = after_mid[..end].trim();
                            if url.starts_with("http://") || url.starts_with("https://") {
                                ui.hyperlink_to(label, url);
                            } else {
                                ui.label(label);
                            }
                            rest = &after_mid[end + 1..];
                            continue;
                        }
                    }
                    ui.label("[");
                    rest = after;
                }
            }
        }
    });
}

pub fn render_release_markdown(ui: &mut egui::Ui, raw_body: &str) {
    let body = strip_mirror_assets_footer(raw_body);
    let mut in_code_block = false;
    let mut code_buf = String::new();

    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            if in_code_block {
                egui::Frame::group(ui.style())
                    .fill(egui::Color32::from_gray(30))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(code_buf.trim_end()).monospace());
                    });
                code_buf.clear();
                in_code_block = false;
            } else {
                in_code_block = true;
            }
            continue;
        }
        if in_code_block {
            code_buf.push_str(line);
            code_buf.push('\n');
            continue;
        }
        if trimmed.is_empty() {
            ui.add_space(4.0);
            continue;
        }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            ui.separator();
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("### ") {
            ui.add_space(3.0);
            ui.label(egui::RichText::new(h).strong().size(15.0));
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("## ") {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(h).strong().size(16.5));
            continue;
        }
        if let Some(h) = trimmed.strip_prefix("# ") {
            ui.add_space(5.0);
            ui.label(egui::RichText::new(h).strong().size(18.0));
            continue;
        }
        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            ui.horizontal_top(|ui| {
                ui.add_space(8.0);
                ui.label("•");
                render_inline_markdown(ui, item);
            });
            continue;
        }
        render_inline_markdown(ui, trimmed);
    }

    if in_code_block && !code_buf.is_empty() {
        egui::Frame::group(ui.style())
            .fill(egui::Color32::from_gray(30))
            .show(ui, |ui| {
                ui.label(egui::RichText::new(code_buf.trim_end()).monospace());
            });
    }
}

fn download_progress_bar(ui: &mut egui::Ui, name: &str, done: u64, total: u64) {
    let fraction = if total > 0 {
        (done as f32 / total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let text = if total > 0 {
        format!(
            "{name} · {} / {} ({:.0}%)",
            core::format_size(done),
            core::format_size(total),
            fraction * 100.0
        )
    } else {
        format!("{name} · {}", core::format_size(done))
    };
    ui.add(egui::ProgressBar::new(fraction).animate(true).text(text));
}

/// Строка статуса скачивания. Возвращает true, если нажат крестик «скрыть».
fn download_status_row(
    ui: &mut egui::Ui,
    fname: &str,
    res: &Result<PathBuf, String>,
    ok_label: &str,
    open_folder_label: &str,
    dismiss_hint: &str,
) -> bool {
    let mut dismiss = false;
    ui.horizontal_wrapped(|ui| {
        match res {
            Ok(path) => {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("✓ {ok_label}: {fname}"))
                            .color(egui::Color32::from_rgb(76, 195, 102)),
                    )
                    .wrap(),
                );
                if ui.small_button(open_folder_label).clicked() {
                    if let Some(parent) = path.parent() {
                        let _ = open::that(parent);
                    }
                }
            }
            Err(err) => {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("✕ {fname}: {err}"))
                            .color(egui::Color32::from_rgb(235, 87, 87)),
                    )
                    .wrap(),
                );
            }
        }
        // Крестик «скрыть» — прижат к правому краю оставшегося пространства.
        // Важно: без with_main_wrap, иначе wrap-раскладка раздувает высоту панели.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .small_button("✕")
                .on_hover_text(dismiss_hint)
                .clicked()
            {
                dismiss = true;
            }
        });
    });
    dismiss
}

impl App {
    pub fn start_download_asset(
        &mut self,
        ctx: &egui::Context,
        repo_url: String,
        asset_url: String,
        asset_name: String,
    ) {
        if self.download_job.is_some() {
            return;
        }

        let custom_target: Option<PathBuf> = if self.cfg.ask_download_dir {
            let start_dir = core::effective_ask_download_dir(&self.cfg);
            let safe_name = core::sanitize_filename(&asset_name);
            let picked = rfd::FileDialog::new()
                .set_directory(&start_dir)
                .set_file_name(&safe_name)
                .save_file();
            match picked {
                Some(path) => {
                    if let Some(parent) = path.parent() {
                        self.cfg.last_ask_download_dir = parent.to_string_lossy().to_string();
                        core::save_last_ask_download_dir(parent);
                    }
                    Some(path)
                }
                None => return,
            }
        } else {
            None
        };

        let display_name = custom_target
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .map(String::from)
            .unwrap_or_else(|| asset_name.clone());

        self.downloading_asset = Some((repo_url.clone(), display_name.clone()));
        self.last_download_status = None;
        self.download_progress = None;

        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let progress_tx = tx.clone();
        let progress_ctx = ctx.clone();
        std::thread::spawn(move || {
            let cb = |done: u64, total: u64| {
                let _ = progress_tx.send(DownloadMsg::Progress { done, total });
                progress_ctx.request_repaint();
            };
            let res = match custom_target {
                Some(path) => core::download_asset_to(&asset_url, &path, &cb),
                None => core::download_asset(&asset_url, &asset_name, &cb),
            };
            let _ = tx.send(DownloadMsg::Done(repo_url, display_name, res));
            ctx.request_repaint();
        });
        self.download_job = Some(rx);
    }

    /// Нижняя панель главного окна: полоса прогресса или итог скачивания.
    /// Показывается только когда модалка описания не открыта на этот же репозиторий.
    pub fn download_bottom_panel(&mut self, ctx: &egui::Context) {
        let covers = |target: &str| self.changelog_url.as_deref() == Some(target);

        let bar: Option<(String, u64, u64)> = match &self.downloading_asset {
            Some((repo_url, name)) if !covers(repo_url) => {
                let (done, total) = self.download_progress.unwrap_or((0, 0));
                Some((name.clone(), done, total))
            }
            _ => None,
        };
        let status: Option<(String, Result<PathBuf, String>)> =
            if bar.is_none() && self.downloading_asset.is_none() {
                match &self.last_download_status {
                    Some((repo_url, fname, res)) if !covers(repo_url) => {
                        Some((fname.clone(), res.clone()))
                    }
                    _ => None,
                }
            } else {
                None
            };

        if bar.is_none() && status.is_none() {
            return;
        }

        let ok_label = self.t("downloaded_ok").to_string();
        let open_folder_label = self.t("open_folder").to_string();
        let dismiss_hint = self.t("dismiss_hint").to_string();

        let mut dismiss = false;
        egui::TopBottomPanel::bottom("download_bottom_bar").show(ctx, |ui| {
            ui.add_space(4.0);
            if let Some((name, done, total)) = bar {
                download_progress_bar(ui, &name, done, total);
            } else if let Some((fname, res)) = status {
                dismiss = download_status_row(
                    ui,
                    &fname,
                    &res,
                    &ok_label,
                    &open_folder_label,
                    &dismiss_hint,
                );
            }
            // Запас снизу: высота панели считается впритык, а у кнопок и кириллицы
            // есть элементы, вылезающие за нижнюю границу rect.
            ui.add_space(6.0);
        });
        if dismiss {
            self.last_download_status = None;
        }
    }

    fn mode_display_name<'a>(&'a self, lang: &str, mode: &str) -> &'a str {
        match mode {
            "tray" => core::tr(&self.i18n, lang, "mode_tray"),
            "scheduler" => core::tr(&self.i18n, lang, "mode_scheduler"),
            _ => core::tr(&self.i18n, lang, "mode_window"),
        }
    }

    fn token_source_display_name<'a>(&'a self, lang: &str, src: &str) -> &'a str {
        match src {
            "env_file" => core::tr(&self.i18n, lang, "token_src_env"),
            "system" => core::tr(&self.i18n, lang, "token_src_sys"),
            _ => core::tr(&self.i18n, lang, "token_src_both"),
        }
    }

    pub fn settings(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.draft.take() else {
            if self.settings_was_open {
                // Настройки закрыты: запись отменяется, горячая клавиша
                // возвращается к значению из конфига.
                self.settings_was_open = false;
                self.hotkey_recording = false;
                let combo = self.cfg.hide_hotkey.clone();
                self.sync_hotkey(&combo, ctx);
            }
            return;
        };
        self.settings_was_open = true;
        let (mut open, mut save) = (true, false);
        let win_title = core::tr(&self.i18n, &d.lang, "settings");
        let mut token_err: Option<String> = None;

        egui::Window::new(win_title)
            .open(&mut open)
            .collapsible(false)
            .show(ctx, |ui| {
                let prev_lang = d.lang.clone();
                egui::ComboBox::from_label(core::tr(&self.i18n, &d.lang, "language"))
                    .selected_text(if d.lang == "ru" {
                        "Русский (ru)"
                    } else {
                        "English (en)"
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut d.lang, "en".to_string(), "English (en)");
                        ui.selectable_value(&mut d.lang, "ru".to_string(), "Русский (ru)");
                    });
                if d.lang != prev_lang {
                    self.cfg.lang = d.lang.clone();
                    if let Ok(mut live) = core::load_config() {
                        live.lang = d.lang.clone();
                        let _ = core::save_config(&live);
                    }
                }

                ui.separator();

                let mode_selected = self.mode_display_name(&d.lang, &d.mode).to_string();
                let mode_opts = [
                    ("window", self.mode_display_name(&d.lang, "window").to_string()),
                    ("tray", self.mode_display_name(&d.lang, "tray").to_string()),
                    (
                        "scheduler",
                        self.mode_display_name(&d.lang, "scheduler").to_string(),
                    ),
                ];
                let mode_label = core::tr(&self.i18n, &d.lang, "mode");
                let help_hint = core::tr(&self.i18n, &d.lang, "mode_help_hint");

                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("settings_mode_combo")
                        .selected_text(mode_selected)
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for (val, text) in &mode_opts {
                                ui.selectable_value(&mut d.mode, (*val).to_string(), text);
                            }
                        });
                    if ui.small_button("?").on_hover_text(help_hint).clicked() {
                        self.mode_help_open = true;
                    }
                    ui.label(mode_label);
                });

                ui.add(
                    egui::Slider::new(&mut d.interval_hours, 1..=23)
                        .text(core::tr(&self.i18n, &d.lang, "interval_hours")),
                );
                ui.checkbox(
                    &mut d.check_on_start,
                    core::tr(&self.i18n, &d.lang, "check_on_start"),
                );
                ui.checkbox(
                    &mut d.include_prereleases,
                    core::tr(&self.i18n, &d.lang, "include_prereleases"),
                );
                let skip_hint = core::tr(&self.i18n, &d.lang, "skip_error_repos_hint");
                ui.checkbox(
                    &mut d.skip_error_repos,
                    core::tr(&self.i18n, &d.lang, "skip_error_repos"),
                )
                .on_hover_text(skip_hint);
                ui.checkbox(
                    &mut d.close_to_tray,
                    core::tr(&self.i18n, &d.lang, "close_to_tray"),
                );
                ui.checkbox(
                    &mut d.minimize_to_tray,
                    core::tr(&self.i18n, &d.lang, "minimize_to_tray"),
                );
                ui.checkbox(
                    &mut d.clear_logs_on_exit,
                    core::tr(&self.i18n, &d.lang, "clear_logs_on_exit"),
                );

                let hk_label = core::tr(&self.i18n, &d.lang, "hide_hotkey").to_string();
                ui.horizontal(|ui| {
                    ui.label(hk_label);
                    if self.hotkey_recording {
                        let rec = core::tr(&self.i18n, &d.lang, "hotkey_recording");
                        ui.label(
                            egui::RichText::new(rec).color(egui::Color32::from_rgb(245, 165, 36)),
                        );
                    } else if ui.button(&d.hide_hotkey).clicked() {
                        self.stop_hotkey_now();
                        self.hotkey_recording = true;
                    }
                });
                if self.hotkey_recording {
                    let captured = ctx.input(|i| {
                        for ev in &i.events {
                            if let egui::Event::Key {
                                key,
                                pressed: true,
                                modifiers,
                                ..
                            } = ev
                            {
                                let Some(name) = key_combo_name(*key) else {
                                    continue;
                                };
                                if !(modifiers.ctrl || modifiers.alt || modifiers.shift) {
                                    continue;
                                }
                                let mut parts: Vec<&str> = Vec::new();
                                if modifiers.ctrl {
                                    parts.push("Ctrl");
                                }
                                if modifiers.alt {
                                    parts.push("Alt");
                                }
                                if modifiers.shift {
                                    parts.push("Shift");
                                }
                                parts.push(name.as_str());
                                return Some(parts.join("+"));
                            }
                        }
                        None
                    });
                    if let Some(combo) = captured {
                        d.hide_hotkey = combo;
                        self.hotkey_recording = false;
                    } else if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        self.hotkey_recording = false;
                        let combo = self.cfg.hide_hotkey.clone();
                        self.sync_hotkey(&combo, ctx);
                    }
                }

                ui.separator();
                ui.checkbox(
                    &mut d.ask_download_dir,
                    core::tr(&self.i18n, &d.lang, "ask_download_dir"),
                );
                ui.add_enabled_ui(!d.ask_download_dir, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(core::tr(&self.i18n, &d.lang, "download_dir"));
                        let hint = core::tr(&self.i18n, &d.lang, "download_dir_hint");
                        ui.add(
                            egui::TextEdit::singleline(&mut d.download_dir)
                                .hint_text(hint)
                                .desired_width(210.0),
                        );
                        if ui.small_button("📂").clicked() {
                            let target = core::effective_download_dir(&d);
                            let _ = std::fs::create_dir_all(&target);
                            let _ = open::that(&target);
                        }
                    });
                });

                ui.separator();
                let tok_selected = self
                    .token_source_display_name(&d.lang, &d.token_source)
                    .to_string();
                let tok_opts = [
                    (
                        "both",
                        self.token_source_display_name(&d.lang, "both").to_string(),
                    ),
                    (
                        "env_file",
                        self.token_source_display_name(&d.lang, "env_file")
                            .to_string(),
                    ),
                    (
                        "system",
                        self.token_source_display_name(&d.lang, "system").to_string(),
                    ),
                ];
                ui.horizontal(|ui| {
                    egui::ComboBox::from_label(core::tr(&self.i18n, &d.lang, "token_source"))
                        .selected_text(tok_selected)
                        .show_ui(ui, |ui| {
                            for (val, text) in &tok_opts {
                                ui.selectable_value(&mut d.token_source, (*val).to_string(), text);
                            }
                        });
                    let th = core::tr(&self.i18n, &d.lang, "token_help_hint");
                    if ui.small_button("?").on_hover_text(th).clicked() {
                        self.token_help_open = true;
                    }
                });

                let rm_label = core::tr(&self.i18n, &d.lang, "remove_env");
                let set_hint = core::tr(&self.i18n, &d.lang, "token_set");
                let not_set_hint = core::tr(&self.i18n, &d.lang, "token_not_set");

                ui.horizontal(|ui| {
                    ui.label("GitHub");
                    let hint = if core::token("GITHUB_TOKEN").is_some() {
                        set_hint
                    } else {
                        not_set_hint
                    };
                    ui.add(
                        egui::TextEdit::singleline(&mut self.github)
                            .password(true)
                            .hint_text(hint),
                    );
                    if ui.small_button(rm_label).clicked() {
                        if let Err(e) = core::set_token("GITHUB_TOKEN", "") {
                            token_err = Some(e);
                        }
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("GitLab");
                    let hint = if core::token("GITLAB_TOKEN").is_some() {
                        set_hint
                    } else {
                        not_set_hint
                    };
                    ui.add(
                        egui::TextEdit::singleline(&mut self.gitlab)
                            .password(true)
                            .hint_text(hint),
                    );
                    if ui.small_button(rm_label).clicked() {
                        if let Err(e) = core::set_token("GITLAB_TOKEN", "") {
                            token_err = Some(e);
                        }
                    }
                });

                save = ui.button(core::tr(&self.i18n, &d.lang, "save")).clicked();
            });

        if let Some(e) = token_err {
            self.push_info_log(e);
        }

        if save {
            match self.save_settings(&d) {
                Ok(()) => self.push_info_log(self.t("settings_saved").into()),
                Err(e) => self.push_info_log(e),
            }
            let combo = self.cfg.hide_hotkey.clone();
            self.sync_hotkey(&combo, ctx);
        } else if open {
            self.draft = Some(d);
        }
    }

    pub fn mode_help_window(&mut self, ctx: &egui::Context) {
        if !self.mode_help_open {
            return;
        }
        let mut open = true;
        let title = self.t("mode_help_title").to_string();
        let body = self.t("mode_help_body").to_string();

        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .max_width(460.0)
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                ui.spacing_mut().item_spacing.y = 6.0;
                for block in body.split("\n\n") {
                    for (idx, line) in block.lines().enumerate() {
                        if idx == 0 {
                            ui.label(egui::RichText::new(line).strong().size(14.5));
                        } else {
                            ui.horizontal_top(|ui| {
                                ui.add_space(6.0);
                                ui.add(egui::Label::new(line).wrap());
                            });
                        }
                    }
                    ui.add_space(4.0);
                }
            });

        if !open {
            self.mode_help_open = false;
        }
    }

    pub fn token_help_window(&mut self, ctx: &egui::Context) {
        if !self.token_help_open {
            return;
        }
        let mut open = true;
        let title = self.t("token_help_title").to_string();
        let body = self.t("token_help_body").to_string();

        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .max_width(460.0)
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                ui.spacing_mut().item_spacing.y = 6.0;
                for block in body.split("\n\n") {
                    for (idx, line) in block.lines().enumerate() {
                        if idx == 0 {
                            ui.label(egui::RichText::new(line).strong().size(14.5));
                        } else {
                            ui.horizontal_top(|ui| {
                                ui.add_space(6.0);
                                ui.add(egui::Label::new(line).wrap());
                            });
                        }
                    }
                    ui.add_space(4.0);
                }
            });

        if !open {
            self.token_help_open = false;
        }
    }

    pub fn edit_window(&mut self, ctx: &egui::Context) {
        let Some((old_url, mut edit_name, mut edit_url)) = self.editing.take() else {
            return;
        };
        let mut open = true;
        let mut save = false;
        let mut cancel = false;
        let title = self.t("edit_title").to_string();
        let name_hint = self.t("name_hint").to_string();
        let url_hint = self.t("url_hint").to_string();
        let save_label = self.t("save").to_string();
        let cancel_label = self.t("cancel").to_string();

        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut edit_name)
                            .hint_text(&name_hint)
                            .desired_width(340.0),
                    );
                    let label = core::source_label(&edit_url);
                    if !label.is_empty() {
                        ui.label(egui::RichText::new(format!("({label})")).weak());
                    }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut edit_url)
                        .hint_text(&url_hint)
                        .desired_width(340.0),
                );
                ui.horizontal(|ui| {
                    if ui.button(&save_label).clicked() {
                        save = true;
                    }
                    if ui.button(&cancel_label).clicked() {
                        cancel = true;
                    }
                });
            });

        if save {
            match core::edit_repo(&old_url, &edit_name, &edit_url) {
                Ok(()) => self.reload(),
                Err(e) => self.push_info_log(e),
            }
        } else if open && !cancel {
            self.editing = Some((old_url, edit_name, edit_url));
        }
    }

    pub fn changelog_window(&mut self, ctx: &egui::Context) {
        let Some(url) = self.changelog_url.clone() else {
            return;
        };
        let repo_name = self
            .cfg
            .repos
            .iter()
            .find(|r| r.url == url)
            .map(|r| core::display_repo_name(&r.name, &r.url))
            .unwrap_or_else(|| url.clone());
        let Some(rel) = self.state.get(&url).cloned() else {
            self.changelog_url = None;
            self.last_download_status = None;
            return;
        };

        let mut open = true;
        let win_title = format!("{} — {} ({})", self.t("changelog_title"), repo_name, rel.tag);
        let open_browser_label = self.t("open_in_browser").to_string();
        let no_notes_label = self.t("no_release_notes").to_string();
        let assets_label = self.t("assets_header").to_string();
        let no_assets_label = self.t("no_assets").to_string();
        let download_label = self.t("download_btn").to_string();
        let downloading_label = self.t("downloading").to_string();
        let downloaded_ok_label = self.t("downloaded_ok").to_string();
        let open_folder_label = self.t("open_folder").to_string();
        let dismiss_hint = self.t("dismiss_hint").to_string();
        let pre_label = self.t("prerelease_badge").to_string();
        let lang = self.cfg.lang.clone();

        let mut pending_download: Option<(String, String)> = None;
        let mut dismiss_status = false;

        egui::Window::new(win_title)
            .open(&mut open)
            .collapsible(false)
            .default_size([560.0, 440.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(&rel.tag);
                    if rel.is_prerelease {
                        ui.label(
                            egui::RichText::new(format!("[{pre_label}]"))
                                .color(egui::Color32::from_rgb(245, 165, 36)),
                        );
                    }
                    if let Some((ago, exact)) = core::format_release_age(&rel.published_at, &lang) {
                        ui.label(
                            egui::RichText::new(format!("({ago} · {exact})"))
                                .color(egui::Color32::GRAY),
                        );
                    }
                    if rel.link.starts_with("http") && ui.button(&open_browser_label).clicked() {
                        let _ = open::that(&rel.link);
                    }
                });
                ui.separator();

                egui::ScrollArea::vertical()
                    .id_salt("changelog_body_scroll")
                    .max_height(250.0)
                    .show(ui, |ui| {
                        if rel.body.trim().is_empty() {
                            ui.label(
                                egui::RichText::new(&no_notes_label).color(egui::Color32::GRAY),
                            );
                        } else {
                            render_release_markdown(ui, &rel.body);
                        }
                    });

                ui.separator();
                ui.strong(&assets_label);
                if rel.assets.is_empty() {
                    ui.label(egui::RichText::new(&no_assets_label).color(egui::Color32::GRAY));
                } else {
                    let is_busy = self.download_job.is_some();
                    egui::ScrollArea::vertical()
                        .id_salt("changelog_assets_scroll")
                        .max_height(120.0)
                        .show(ui, |ui| {
                            for asset in &rel.assets {
                                ui.horizontal(|ui| {
                                    if asset.url.starts_with("http") {
                                        ui.hyperlink_to(&asset.name, &asset.url);
                                    } else {
                                        ui.label(&asset.name);
                                    }
                                    let sz = core::format_size(asset.size);
                                    if !sz.is_empty() {
                                        ui.label(
                                            egui::RichText::new(format!("({sz})"))
                                                .color(egui::Color32::GRAY),
                                        );
                                    }
                                    if asset.url.starts_with("http") {
                                        let is_this_downloading = self
                                            .downloading_asset
                                            .as_ref()
                                            .map(|(r_url, a_name)| {
                                                r_url == &url && a_name == &asset.name
                                            })
                                            .unwrap_or(false);
                                        if is_this_downloading {
                                            ui.spinner();
                                            ui.label(&downloading_label);
                                        } else if ui
                                            .add_enabled(
                                                !is_busy,
                                                egui::Button::new(format!("⬇ {download_label}")),
                                            )
                                            .clicked()
                                        {
                                            pending_download =
                                                Some((asset.url.clone(), asset.name.clone()));
                                        }
                                    }
                                });
                            }
                        });
                }

                if let Some((dl_url, dl_name)) = &self.downloading_asset {
                    if dl_url == &url {
                        let (done, total) = self.download_progress.unwrap_or((0, 0));
                        ui.add_space(4.0);
                        download_progress_bar(ui, dl_name, done, total);
                    }
                }

                if let Some((status_repo_url, fname, res)) = &self.last_download_status {
                    if status_repo_url == &url {
                        ui.add_space(4.0);
                        dismiss_status = download_status_row(
                            ui,
                            fname,
                            res,
                            &downloaded_ok_label,
                            &open_folder_label,
                            &dismiss_hint,
                        );
                    }
                }
            });

        if dismiss_status {
            self.last_download_status = None;
        }

        if let Some((asset_url, asset_name)) = pending_download {
            self.start_download_asset(ctx, url.clone(), asset_url, asset_name);
        }

        if !open {
            self.changelog_url = None;
        }
    }

    pub fn import_export_window(&mut self, ctx: &egui::Context) {
        if !self.import_export_open {
            return;
        }
        let mut open = true;
        let title = self.t("import_export_title").to_string();
        let copy_label = self.t("export_copy").to_string();
        let copied_msg = self.t("export_copied").to_string();
        let import_hint = self.t("import_hint").to_string();
        let import_btn = self.t("import_btn").to_string();
        let import_res_label = self.t("import_result").to_string();
        let exported = core::export_repos_text(&self.cfg);

        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .default_size([500.0, 380.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button(&copy_label).clicked() {
                        ui.output_mut(|o| o.copied_text = exported.clone());
                        self.import_status = copied_msg.clone();
                    }
                    if !self.import_status.is_empty() {
                        ui.label(
                            egui::RichText::new(&self.import_status)
                                .color(egui::Color32::from_rgb(76, 195, 102)),
                        );
                    }
                });
                egui::ScrollArea::vertical()
                    .id_salt("export_scroll")
                    .max_height(130.0)
                    .show(ui, |ui| {
                        let mut ro = exported.clone();
                        ui.add(
                            egui::TextEdit::multiline(&mut ro)
                                .desired_width(f32::INFINITY)
                                .desired_rows(5),
                        );
                    });

                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("import_scroll")
                    .max_height(130.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.import_buf)
                                .hint_text(&import_hint)
                                .desired_width(f32::INFINITY)
                                .desired_rows(5),
                        );
                    });
                if ui.button(&import_btn).clicked() {
                    match core::import_repos_text(&self.import_buf) {
                        Ok(count) => {
                            self.import_status = format!("{import_res_label}: {count}");
                            self.import_buf.clear();
                            self.reload();
                        }
                        Err(e) => self.import_status = e,
                    }
                }
            });

        if !open {
            self.import_export_open = false;
        }
    }
}
