use chrono::{DateTime, Local, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    pub lang: String, // en | ru
    pub mode: String, // window | tray | scheduler
    pub interval_hours: u64,
    pub include_prereleases: bool,
    pub skip_error_repos: bool,
    pub hide_hotkey: String,
    pub check_on_start: bool,
    pub close_to_tray: bool,
    pub minimize_to_tray: bool,
    pub clear_logs_on_exit: bool,
    pub token_source: String, // env_file | system | both
    pub ask_download_dir: bool,
    pub download_dir: String,
    pub last_ask_download_dir: String,
    pub sort_by: String,
    pub window_width: f32,
    pub window_height: f32,
    pub logs_width: f32,
    pub repos: Vec<Repo>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            lang: "en".into(),
            mode: "window".into(),
            interval_hours: 6,
            include_prereleases: false,
            skip_error_repos: false,
            hide_hotkey: "Ctrl+D".into(),
            check_on_start: false,
            close_to_tray: false,
            minimize_to_tray: false,
            clear_logs_on_exit: false,
            token_source: "both".into(),
            ask_download_dir: false,
            download_dir: String::new(),
            last_ask_download_dir: String::new(),
            sort_by: "added_asc".into(),
            window_width: 960.0,
            window_height: 540.0,
            logs_width: 340.0,
            repos: vec![],
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Repo {
    pub name: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ReleaseAsset {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Release {
    pub tag: String,
    pub link: String,
    /// ok | new | empty | error | pending
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub checked_at: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub is_prerelease: bool,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
}

pub type State = BTreeMap<String, Release>;
pub type I18nMap = HashMap<String, HashMap<String, String>>;

/// Адрес локального сервера трея: защита от двойного запуска
/// и канал команды «завершиться» от окна к трей-процессу.
pub const TRAY_ADDR: &str = "127.0.0.1:47653";

const EMBEDDED_I18N: &str = include_str!("../i18n.json");
const MAX_LOG_LINES: usize = 300;

pub fn load_i18n() -> I18nMap {
    let external = fs::read_to_string(dir().join("i18n.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<I18nMap>(s.trim_start_matches('\u{feff}')).ok());
    external.unwrap_or_else(|| serde_json::from_str(EMBEDDED_I18N).unwrap_or_default())
}

pub fn tr<'a>(i18n: &'a I18nMap, lang: &str, key: &'a str) -> &'a str {
    i18n.get(lang)
        .and_then(|m| m.get(key))
        .or_else(|| i18n.get("en").and_then(|m| m.get(key)))
        .map(String::as_str)
        .unwrap_or(key)
}

pub fn dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_default()
}

pub fn default_system_downloads() -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p = PathBuf::from(profile).join("Downloads");
        if p.exists() {
            return p;
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let p = PathBuf::from(home).join("Downloads");
        if p.exists() {
            return p;
        }
    }
    dir().join("downloads")
}

pub fn effective_download_dir(c: &Config) -> PathBuf {
    let trimmed = c.download_dir.trim();
    if !trimmed.is_empty() {
        return PathBuf::from(trimmed);
    }
    default_system_downloads()
}

pub fn effective_ask_download_dir(c: &Config) -> PathBuf {
    let last = c.last_ask_download_dir.trim();
    if !last.is_empty() {
        let p = PathBuf::from(last);
        if p.exists() {
            return p;
        }
    }
    effective_download_dir(c)
}

pub fn save_last_ask_download_dir(path: &Path) {
    let dir_str = path.to_string_lossy().to_string();
    if dir_str.trim().is_empty() {
        return;
    }
    if let Ok(mut c) = load_config() {
        if c.last_ask_download_dir != dir_str {
            c.last_ask_download_dir = dir_str;
            let _ = save_config(&c);
        }
    }
}

pub fn sanitize_filename(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|ch| match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    if cleaned.is_empty() {
        "release_asset.bin".into()
    } else {
        cleaned
    }
}

fn unique_target_path(folder: &Path, filename: &str) -> PathBuf {
    let candidate = folder.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = Path::new(filename)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    for idx in 1..1000 {
        let next_name = if ext.is_empty() {
            format!("{stem} ({idx})")
        } else {
            format!("{stem} ({idx}).{ext}")
        };
        let next_path = folder.join(next_name);
        if !next_path.exists() {
            return next_path;
        }
    }
    candidate
}

fn download_stream_to(
    asset_url: &str,
    target: &Path,
    progress: &dyn Fn(u64, u64),
) -> Result<PathBuf, String> {
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let tmp = target.with_extension("part");

    let mut req = ureq::get(asset_url)
        .timeout(Duration::from_secs(300))
        .set("User-Agent", "release-tracker");
    if asset_url.starts_with("https://api.github.com/")
        || asset_url.starts_with("https://github.com/")
    {
        if let Some(t) = token("GITHUB_TOKEN") {
            req = req.set("Authorization", &format!("Bearer {t}"));
        }
    } else if asset_url.starts_with("https://gitlab.com/") {
        if let Some(t) = token("GITLAB_TOKEN") {
            req = req.set("PRIVATE-TOKEN", &t);
        }
    }

    let resp = req.call().map_err(|e| e.to_string())?;
    let total = resp
        .header("content-length")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let mut reader = resp.into_reader();
    let mut file = fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 32 * 1024];
    let mut done: u64 = 0;
    loop {
        let n = reader.read(&mut buf).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            e.to_string()
        })?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut file, &buf[..n]).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            e.to_string()
        })?;
        done += n as u64;
        progress(done, total);
    }
    drop(file);
    if target.exists() {
        let _ = fs::remove_file(target);
    }
    fs::rename(&tmp, target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })?;
    Ok(target.to_path_buf())
}

pub fn download_asset(
    asset_url: &str,
    asset_name: &str,
    progress: &dyn Fn(u64, u64),
) -> Result<PathBuf, String> {
    let cfg = load_config().unwrap_or_default();
    let folder = effective_download_dir(&cfg);
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let safe_name = sanitize_filename(asset_name);
    let target = unique_target_path(&folder, &safe_name);
    download_stream_to(asset_url, &target, progress)
}

pub fn download_asset_to(
    asset_url: &str,
    target_path: &Path,
    progress: &dyn Fn(u64, u64),
) -> Result<PathBuf, String> {
    download_stream_to(asset_url, target_path, progress)
}

pub fn format_size(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn load_logs() -> Vec<String> {
    fs::read_to_string(dir().join("tracker.log"))
        .ok()
        .map(|s| s.lines().map(String::from).collect())
        .unwrap_or_default()
}

pub fn append_logs(lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let stamp = Local::now().format("%d.%m.%Y %H:%M:%S").to_string();
    let mut all = load_logs();
    for l in lines {
        all.push(format!("[{stamp}] {l}"));
    }
    if all.len() > MAX_LOG_LINES {
        all = all.split_off(all.len() - MAX_LOG_LINES);
    }
    let _ = fs::write(dir().join("tracker.log"), all.join("\n") + "\n");
}

pub fn clear_logs() {
    let _ = fs::write(dir().join("tracker.log"), "");
}

pub fn source_label(url: &str) -> String {
    let host = url
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_lowercase();

    match host.as_str() {
        "github.com" | "www.github.com" => "GitHub".into(),
        "gitlab.com" | "www.gitlab.com" => "GitLab".into(),
        "codeberg.org" => "Codeberg".into(),
        "git.gtahub.st" | "gtahub.st" => "GTA HUB".into(),
        h if h.contains("github") => "GitHub".into(),
        h if h.contains("gitlab") => "GitLab".into(),
        h if h.contains("gitea") => "Gitea".into(),
        h if h.contains("forgejo") => "Forgejo".into(),
        "" => String::new(),
        other => other.strip_prefix("git.").unwrap_or(other).to_string(),
    }
}

pub fn infer_repo_name(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let without_releases = trimmed.split("/-/").next().unwrap_or(trimmed);
    let last = without_releases
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim();
    let clean = last.rsplit("--").next().unwrap_or(last);
    if clean.is_empty() {
        "Repo".into()
    } else {
        clean.to_string()
    }
}

fn strip_source_label(name: &str, url: &str) -> String {
    let trimmed = name.trim();
    let label = source_label(url);
    if label.is_empty() {
        return trimmed.to_string();
    }
    let suffix = format!(" ({label})");
    if trimmed.len() >= suffix.len() && trimmed.ends_with(&suffix) {
        trimmed[..trimmed.len() - suffix.len()].trim_end().to_string()
    } else {
        trimmed.to_string()
    }
}

/// Normalizes a name for storage: trims, drops a trailing source label
/// matching the url, and infers a name from the url when nothing remains.
pub fn normalize_repo_name(name: &str, url: &str) -> String {
    let base = strip_source_label(name, url);
    if base.is_empty() {
        infer_repo_name(url)
    } else {
        base
    }
}

/// Full name for display: stored base name + " (source)" derived from the url.
pub fn display_repo_name(name: &str, url: &str) -> String {
    let base = normalize_repo_name(name, url);
    let label = source_label(url);
    if label.is_empty() {
        base
    } else {
        format!("{base} ({label})")
    }
}

pub fn parse_published_ts(iso: &str) -> Option<i64> {
    if iso.trim().is_empty() {
        return None;
    }
    DateTime::parse_from_rfc3339(iso.trim())
        .ok()
        .map(|dt| dt.timestamp())
}

pub fn format_release_age(iso: &str, lang: &str) -> Option<(String, String)> {
    let ts = parse_published_ts(iso)?;
    let dt_utc = Utc.timestamp_opt(ts, 0).single()?;
    let dt_local = dt_utc.with_timezone(&Local);
    let exact = dt_local.format("%d.%m.%Y %H:%M").to_string();

    let diff_secs = (Utc::now().timestamp() - ts).max(0);
    let mins = diff_secs / 60;
    let hours = diff_secs / 3600;
    let days = diff_secs / 86400;
    let months = days / 30;
    let years = days / 365;

    let ago = if lang == "ru" {
        if mins < 1 {
            "только что".into()
        } else if hours < 1 {
            format!("{mins} мин. назад")
        } else if days < 1 {
            format!("{hours} ч. назад")
        } else if days < 30 {
            format!("{days} дн. назад")
        } else if years < 1 {
            format!("{months} мес. назад")
        } else {
            format!("{years} г. назад")
        }
    } else if mins < 1 {
        "just now".into()
    } else if hours < 1 {
        format!("{mins}m ago")
    } else if days < 1 {
        format!("{hours}h ago")
    } else if days < 30 {
        format!("{days}d ago")
    } else if years < 1 {
        format!("{months}mo ago")
    } else {
        format!("{years}y ago")
    };

    Some((ago, exact))
}

pub fn effective_status(rel: Option<&Release>) -> &str {
    match rel {
        None => "pending",
        Some(r) => {
            if r.status.is_empty() {
                if r.tag.is_empty() {
                    "pending"
                } else {
                    "ok"
                }
            } else {
                r.status.as_str()
            }
        }
    }
}

pub fn load_config() -> Result<Config, String> {
    match fs::read_to_string(dir().join("config.json")) {
        Ok(s) => {
            let mut cfg: Config = serde_json::from_str(s.trim_start_matches('\u{feff}'))
                .map_err(|e| format!("config.json: {e}"))?;
            let mut changed = false;
            for r in &mut cfg.repos {
                let formatted = normalize_repo_name(&r.name, &r.url);
                if r.name != formatted {
                    r.name = formatted;
                    changed = true;
                }
            }
            if changed {
                let _ = save_config(&cfg);
            }
            Ok(cfg)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(e.to_string()),
    }
}

fn write<T: Serialize>(file: &str, value: &T) -> Result<(), String> {
    let tmp = dir().join(format!("{file}.tmp"));
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    fs::write(&tmp, text)
        .and_then(|_| fs::rename(&tmp, dir().join(file)))
        .map_err(|e| e.to_string())
}

pub fn save_config(c: &Config) -> Result<(), String> {
    write("config.json", c)
}

pub fn save_layout(win_w: f32, win_h: f32, logs_w: f32) {
    if let Ok(mut c) = load_config() {
        c.window_width = win_w.max(480.0);
        c.window_height = win_h.max(300.0);
        c.logs_width = logs_w.max(150.0);
        let _ = save_config(&c);
    }
}

pub fn save_sort_by(sort_by: &str) {
    if let Ok(mut c) = load_config() {
        if c.sort_by != sort_by {
            c.sort_by = sort_by.to_string();
            let _ = save_config(&c);
        }
    }
}

pub fn load_state() -> State {
    fs::read_to_string(dir().join("state.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn clear_new_flag(url: &str) {
    let mut state = load_state();
    if let Some(rel) = state.get_mut(url) {
        if rel.status == "new" {
            rel.status = "ok".into();
            let _ = write("state.json", &state);
        }
    }
}

pub fn clear_all_new_flags() {
    let mut state = load_state();
    let mut changed = false;
    for (k, rel) in state.iter_mut() {
        if k != "last_check" && rel.status == "new" {
            rel.status = "ok".into();
            changed = true;
        }
    }
    if changed {
        let _ = write("state.json", &state);
    }
}

pub fn add(name: &str, url: &str) -> Result<(), String> {
    let i18n = load_i18n();
    let mut c = load_config()?;
    let url = url.trim().trim_end_matches('/');
    if !url.starts_with("http") {
        return Err(tr(&i18n, &c.lang, "err_name_url").into());
    }
    if c.repos.iter().any(|r| r.url == url) {
        return Err(tr(&i18n, &c.lang, "err_duplicate").into());
    }
    let full_name = normalize_repo_name(name, url);
    c.repos.push(Repo {
        name: full_name,
        url: url.into(),
        kind: None,
    });
    save_config(&c)
}

pub fn edit_repo(old_url: &str, new_name: &str, new_url: &str) -> Result<(), String> {
    let i18n = load_i18n();
    let mut c = load_config()?;
    let clean_url = new_url.trim().trim_end_matches('/');
    if !clean_url.starts_with("http") {
        return Err(tr(&i18n, &c.lang, "err_name_url").into());
    }
    if clean_url != old_url && c.repos.iter().any(|r| r.url == clean_url) {
        return Err(tr(&i18n, &c.lang, "err_duplicate").into());
    }
    let formatted_name = normalize_repo_name(new_name, clean_url);
    if let Some(repo) = c.repos.iter_mut().find(|r| r.url == old_url) {
        repo.name = formatted_name;
        repo.url = clean_url.to_string();
        if clean_url != old_url {
            repo.kind = None;
        }
    }
    save_config(&c)?;

    if clean_url != old_url {
        let mut state = load_state();
        if let Some(rel) = state.remove(old_url) {
            state.insert(clean_url.to_string(), rel);
            let _ = write("state.json", &state);
        }
    }
    Ok(())
}

pub fn export_repos_text(c: &Config) -> String {
    c.repos
        .iter()
        .map(|r| format!("{} | {}", display_repo_name(&r.name, &r.url), r.url))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn import_repos_text(raw: &str) -> Result<usize, String> {
    let trimmed = raw.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return Ok(0);
    }
    let mut c = load_config()?;
    let mut added = 0usize;

    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        let repos: Vec<Repo> = if trimmed.starts_with('[') {
            serde_json::from_str(trimmed).map_err(|e| e.to_string())?
        } else {
            serde_json::from_str::<Config>(trimmed)
                .map_err(|e| e.to_string())?
                .repos
        };
        for r in repos {
            let u = r.url.trim().trim_end_matches('/');
            if u.starts_with("http") && !c.repos.iter().any(|ex| ex.url == u) {
                c.repos.push(Repo {
                    name: normalize_repo_name(&r.name, u),
                    url: u.to_string(),
                    kind: r.kind,
                });
                added += 1;
            }
        }
    } else {
        for line in trimmed.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            let (name_part, url_part) = if let Some((n, u)) = l.split_once('|') {
                (n.trim(), u.trim())
            } else {
                ("", l)
            };
            let u = url_part.trim_end_matches('/');
            if u.starts_with("http") && !c.repos.iter().any(|ex| ex.url == u) {
                c.repos.push(Repo {
                    name: normalize_repo_name(name_part, u),
                    url: u.to_string(),
                    kind: None,
                });
                added += 1;
            }
        }
    }

    if added > 0 {
        save_config(&c)?;
    }
    Ok(added)
}

pub fn token(key: &str) -> Option<String> {
    let source = load_config()
        .map(|c| c.token_source)
        .unwrap_or_else(|_| "both".into());
    let from_file = || {
        let text = fs::read_to_string(dir().join(".env")).ok()?;
        text.trim_start_matches('\u{feff}').lines().find_map(|line| {
            let (k, v) = line.trim().split_once('=')?;
            let v = v.trim().trim_matches(|c| c == '"' || c == '\'');
            (k.trim() == key && !v.is_empty()).then(|| v.to_string())
        })
    };
    let system = || std::env::var(key).ok().filter(|v| !v.is_empty());
    match source.as_str() {
        "env_file" => from_file(),
        "system" => system(),
        _ => from_file().or_else(system),
    }
}

pub fn set_token(key: &str, value: &str) -> Result<(), String> {
    let path = dir().join(".env");
    let old = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let mut lines: Vec<String> = old
        .trim_start_matches('\u{feff}')
        .lines()
        .filter(|l| l.split_once('=').map_or(true, |(k, _)| k.trim() != key))
        .map(String::from)
        .collect();
    if !value.trim().is_empty() {
        lines.push(format!("{key}={}", value.trim()));
    }
    fs::write(path, lines.join("\n") + "\n").map_err(|e| e.to_string())
}

fn get(url: &str, kind: &str) -> Result<Vec<Value>, String> {
    let mut req = ureq::get(url)
        .timeout(Duration::from_secs(20))
        .set("User-Agent", "release-tracker");
    if url.starts_with("https://api.github.com/") {
        if let Some(t) = token("GITHUB_TOKEN") {
            req = req.set("Authorization", &format!("Bearer {t}"));
        }
    } else if kind == "gitlab" && url.starts_with("https://gitlab.com/") {
        if let Some(t) = token("GITLAB_TOKEN") {
            req = req.set("PRIVATE-TOKEN", &t);
        }
    }
    req.call()
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())
}

fn extract_assets_from_body(body: &str) -> Vec<ReleaseAsset> {
    let mut out = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .strip_prefix("- [")
            .or_else(|| trimmed.strip_prefix("* ["))
        else {
            continue;
        };
        let Some((name, after_name)) = rest.split_once("](") else {
            continue;
        };
        let Some((url, _)) = after_name.split_once(')') else {
            continue;
        };
        let u = url.trim();
        if u.starts_with("http://") || u.starts_with("https://") {
            out.push(ReleaseAsset {
                name: name.trim().to_string(),
                url: u.to_string(),
                size: 0,
            });
        }
    }
    out
}

fn parse_assets(r: &Value, kind: &str, body: &str) -> Vec<ReleaseAsset> {
    let mut out = Vec::new();
    if kind == "gitlab" {
        if let Some(arr) = r["assets"]["links"].as_array() {
            for a in arr {
                let name = a["name"].as_str().unwrap_or("file").to_string();
                let url = a["direct_asset_url"]
                    .as_str()
                    .or_else(|| a["url"].as_str())
                    .unwrap_or("")
                    .to_string();
                if !url.is_empty() {
                    out.push(ReleaseAsset {
                        name,
                        url,
                        size: 0,
                    });
                }
            }
        }
    } else if let Some(arr) = r["assets"].as_array() {
        for a in arr {
            let name = a["name"].as_str().unwrap_or("file").to_string();
            let url = a["browser_download_url"]
                .as_str()
                .or_else(|| a["url"].as_str())
                .unwrap_or("")
                .to_string();
            let size = a["size"].as_u64().unwrap_or(0);
            if !url.is_empty() {
                out.push(ReleaseAsset { name, url, size });
            }
        }
    }
    if out.is_empty() {
        out = extract_assets_from_body(body);
    }
    out
}

fn latest(repo: &Repo, kind: &str, pre: bool, i18n: &I18nMap, lang: &str) -> Result<Release, String> {
    let (scheme, rest) = repo
        .url
        .split_once("://")
        .ok_or_else(|| tr(i18n, lang, "err_bad_url").to_string())?;
    let (host, path) = rest
        .split_once('/')
        .ok_or_else(|| tr(i18n, lang, "err_no_path").to_string())?;
    let path = path
        .split("/-/")
        .next()
        .unwrap_or(path)
        .trim_end_matches('/')
        .trim_end_matches(".git");
    let short: Vec<&str> = path.split('/').take(2).collect();
    let short = short.join("/");

    let (releases, tags, web) = match kind {
        "gitlab" => {
            let api = format!(
                "{scheme}://{host}/api/v4/projects/{}",
                path.replace('/', "%2F")
            );
            (
                format!("{api}/releases"),
                format!("{api}/repository/tags"),
                format!("{scheme}://{host}/{path}/-/releases"),
            )
        }
        _ => {
            let api = if host == "github.com" {
                format!("https://api.github.com/repos/{short}")
            } else {
                format!("{scheme}://{host}/api/v1/repos/{short}")
            };
            (
                format!("{api}/releases"),
                format!("{api}/tags"),
                format!("{scheme}://{host}/{short}/releases"),
            )
        }
    };

    let list = get(&releases, kind)?;
    let found = list.iter().find(|r| {
        !r["draft"].as_bool().unwrap_or(false) && (pre || !r["prerelease"].as_bool().unwrap_or(false))
    });
    if let Some(r) = found {
        let link = r["html_url"]
            .as_str()
            .or(r["_links"]["self"].as_str())
            .unwrap_or(&web);
        let published = r["published_at"]
            .as_str()
            .or_else(|| r["released_at"].as_str())
            .or_else(|| r["created_at"].as_str())
            .unwrap_or("")
            .to_string();
        let is_pre = r["prerelease"].as_bool().unwrap_or(false)
            || r["upcoming_release"].as_bool().unwrap_or(false);
        let body = r["body"]
            .as_str()
            .or_else(|| r["description"].as_str())
            .unwrap_or("")
            .to_string();
        let assets = parse_assets(r, kind, &body);
        return Ok(Release {
            tag: r["tag_name"].as_str().unwrap_or("?").into(),
            link: link.into(),
            status: "ok".into(),
            error: String::new(),
            checked_at: String::new(),
            published_at: published,
            is_prerelease: is_pre,
            body,
            assets,
        });
    }
    if list.is_empty() {
        if let Some(t) = get(&tags, kind)?.first() {
            let published = t["commit"]["created_at"]
                .as_str()
                .or_else(|| t["created"].as_str())
                .unwrap_or("")
                .to_string();
            let msg = t["message"].as_str().unwrap_or("").to_string();
            return Ok(Release {
                tag: t["name"].as_str().unwrap_or("?").into(),
                link: web,
                status: "ok".into(),
                error: String::new(),
                checked_at: String::new(),
                published_at: published,
                is_prerelease: false,
                body: msg,
                assets: vec![],
            });
        }
    }
    Err(tr(i18n, lang, "err_no_releases").into())
}

fn detect(repo: &Repo, pre: bool, i18n: &I18nMap, lang: &str) -> Result<Release, String> {
    if let Some(k) = &repo.kind {
        return latest(repo, k, pre, i18n, lang);
    }
    if repo.url.contains("://github.com/") {
        latest(repo, "github", pre, i18n, lang)
    } else if repo.url.contains("gitlab") {
        latest(repo, "gitlab", pre, i18n, lang)
    } else {
        latest(repo, "gitea", pre, i18n, lang)
            .or_else(|e| latest(repo, "gitlab", pre, i18n, lang).map_err(|_| e))
    }
}

fn send_release_notification(summary: &str, body: &str) {
    let summary = summary.to_string();
    let body = body.to_string();
    std::thread::spawn(move || {
        let mut notif = notify_rust::Notification::new();
        notif.summary(&summary).body(&body);
        #[cfg(target_os = "linux")]
        notif.action("default", "Open");

        if let Ok(handle) = notif.show() {
            #[cfg(target_os = "linux")]
            handle.wait_for_action(|action| {
                if action == "default" {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = Command::new(exe).arg("gui").spawn();
                    }
                }
            });
            #[cfg(windows)]
            {
                let _ = handle;
                let _ = Command::new("cmd");
            }
        }
    });
}

fn check_one_repo(
    repo: &Repo,
    pre: bool,
    i18n: &I18nMap,
    lang: &str,
    now_short: &str,
    state: &mut State,
    log: &mut Vec<String>,
) {
    let no_rel_msg = tr(i18n, lang, "err_no_releases");
    let shown = display_repo_name(&repo.name, &repo.url);
    match detect(repo, pre, i18n, lang) {
        Ok(mut r) => {
            let prev = state.get(&repo.url).cloned();
            let old_tag = prev.as_ref().filter(|o| !o.tag.is_empty()).map(|o| o.tag.clone());
            let pre_suffix = if r.is_prerelease {
                format!(" [{}]", tr(i18n, lang, "prerelease_badge"))
            } else {
                String::new()
            };
            r.checked_at = now_short.to_string();
            match old_tag {
                Some(o) if o != r.tag => {
                    r.status = "new".into();
                    log.push(format!(
                        "{}: {} {}{} ({} {o})",
                        shown,
                        tr(i18n, lang, "log_new_release"),
                        r.tag,
                        pre_suffix,
                        tr(i18n, lang, "log_was")
                    ));
                    send_release_notification(
                        &format!("{}: {}{}", shown, r.tag, pre_suffix),
                        &r.link,
                    );
                }
                Some(_) => {
                    r.status = if prev.as_ref().map(|p| p.status.as_str()) == Some("new") {
                        "new".into()
                    } else {
                        "ok".into()
                    };
                    log.push(format!(
                        "{}: {} ({}{})",
                        shown,
                        tr(i18n, lang, "log_unchanged"),
                        r.tag,
                        pre_suffix
                    ));
                }
                None => {
                    r.status = "ok".into();
                    log.push(format!(
                        "{}: {} {}{}",
                        shown,
                        tr(i18n, lang, "log_added"),
                        r.tag,
                        pre_suffix
                    ));
                }
            }
            state.insert(repo.url.clone(), r);
        }
        Err(e) => {
            let is_empty = e == no_rel_msg;
            log.push(format!(
                "{}: {}: {e}",
                shown,
                tr(i18n, lang, "log_error")
            ));
            let entry = state.entry(repo.url.clone()).or_default();
            entry.status = if is_empty { "empty".into() } else { "error".into() };
            entry.error = e;
            entry.checked_at = now_short.to_string();
        }
    }
}

pub fn check() -> Vec<String> {
    let i18n = load_i18n();
    let c = match load_config() {
        Ok(c) => c,
        Err(e) => {
            append_logs(std::slice::from_ref(&e));
            return load_logs();
        }
    };
    let lang = c.lang.as_str();
    let mut state = load_state();
    let mut log = vec![];
    let now_short = Local::now().format("%d.%m %H:%M").to_string();

    let mut skipped = 0usize;
    for repo in &c.repos {
        if c.skip_error_repos && effective_status(state.get(&repo.url)) == "error" {
            skipped += 1;
            continue;
        }
        check_one_repo(
            repo,
            c.include_prereleases,
            &i18n,
            lang,
            &now_short,
            &mut state,
            &mut log,
        );
    }
    if skipped > 0 {
        log.push(format!("{}: {}", tr(&i18n, lang, "log_skipped_errors"), skipped));
    }

    let time = Local::now().format("%d.%m.%Y %H:%M").to_string();
    state.insert(
        "last_check".into(),
        Release {
            tag: time,
            link: String::new(),
            ..Default::default()
        },
    );
    if let Err(e) = write("state.json", &state) {
        log.push(e);
    }
    append_logs(&log);
    load_logs()
}

pub fn check_single(target_url: &str) -> Vec<String> {
    let i18n = load_i18n();
    let c = match load_config() {
        Ok(c) => c,
        Err(e) => {
            append_logs(std::slice::from_ref(&e));
            return load_logs();
        }
    };
    let Some(repo) = c.repos.iter().find(|r| r.url == target_url) else {
        return load_logs();
    };
    let lang = c.lang.as_str();
    let mut state = load_state();
    let mut log = vec![];
    let now_short = Local::now().format("%d.%m %H:%M").to_string();

    check_one_repo(
        repo,
        c.include_prereleases,
        &i18n,
        lang,
        &now_short,
        &mut state,
        &mut log,
    );

    if let Err(e) = write("state.json", &state) {
        log.push(e);
    }
    append_logs(&log);
    load_logs()
}
