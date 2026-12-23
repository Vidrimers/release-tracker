**Languages:** 🇬🇧 [English](README.md) · 🇷🇺 [Русский](README.ru.md)

# Release Tracker

Desktop app for Windows that watches git repositories for new releases. It checks GitHub, GitLab, Codeberg, GTA HUB and any self-hosted instance (Gitea/Forgejo and alike) on a timer, notifies you when something new appears, shows changelogs and lets you download release assets — all from one window.

---

## Features

- **Multiple sources** — GitHub, GitLab, Codeberg, GTA HUB, self-hosted git hosts; each repository is labeled with its source automatically.
- **Scheduled checks** — interval timer, check on startup, or a fully background mode (system tray / Windows Task Scheduler).
- **Notifications** — Windows toast notification when a new release is found.
- **Changelog viewer** — open the release notes for any repository right in the app.
- **Asset downloader** — download release assets with a chosen destination folder.
- **Search, filters, sorting** — by name, status (new / errors), source or release date.
- **Bulk check control** — optionally skip repositories that are currently in an error state during mass checks (single-repo check always works).
- **Pre-releases** — include or exclude pre-releases.
- **Import / export** — move your repository list between machines as text or JSON.
- **API tokens** — optional GitHub / GitLab tokens for higher rate limits.
- **Bilingual UI** — English and Russian.

---

## Download

Grab the latest zip from the [Releases](https://github.com/Vidrimers/release-tracker/releases) page, unpack it anywhere and run `tracker.exe`.

The archive contains:

| File | Purpose |
|---|---|
| `tracker.exe` | the application |
| `i18n.json` | UI translations (keep it next to the exe) |

Your own `config.json`, `state.json` and logs are created next to the exe on first run.

---

## Build from source

Requirements: [Rust](https://rustup.rs) with MSVC Build Tools.

```bat
build.bat
```

This bumps the version in `VERSION`, builds a release binary and copies `tracker.exe` to the project root. Then:

```bat
run.bat
```

Alternatively, plain Cargo works too:

```bat
cargo build --release
```

---

## Usage

1. Start `tracker.exe`.
2. Paste a repository URL (and optionally a name) into the top bar and press **Add**. The source label — e.g. `(GitHub)` or `(GTA HUB)` — is derived from the URL automatically; the stored name stays the base name.
3. Press **Check now** to check everything, or hover a row and press 🔄 to check a single repository.
4. Open **Settings** to pick the check interval, run mode, pre-release handling and other options.

Repository list, settings and state live in `config.json` / `state.json` next to the exe.

---

## Cutting a release (maintainers)

1. Run `release.bat` — it walks you through the version bump (interactive `version.ps1`), then commits, pushes and tags `YYYY.MM.N`.
2. Pushing the tag triggers GitHub Actions (`.github/workflows/release.yml`): the tag is verified against `VERSION`, the app is built, packed into `release-tracker-<version>.zip` and published as a GitHub Release.

Regular work does not need the script: commit and push as usual — `.github/workflows/build.yml` builds an artifact on every push.
