# Smooth Ember

A native Windows 11 desktop and taskbar built on [Smooth](https://github.com/fursonek/smooth). Place clocks, media, AI limits and system monitors on separate displays, then choose how much of the bar to give to running apps.

**[Download Build 6 for Windows x64](https://github.com/Scramblrrrr/Smooth-Ember/releases/download/ember-6/Smooth-Ember-6-win-x64.zip)** · [Setup and troubleshooting](EMBER.md) · [Release notes](https://github.com/Scramblrrrr/Smooth-Ember/releases/tag/ember-6)

![Ember’s layout editor showing a clock, local weather, a media card and the widget palette using sample data](docs/ember-layout.png)

## Get started

1. Extract the Windows ZIP. Quit any running copy of Smooth or Ember from **Settings → About → Quit**.
2. Run `Smooth-Ember.exe` as a regular user. This is an unsigned community build. For a preview alongside the Windows taskbar, launch it with `--try`.
3. Right-click the bar and open **Settings → Ember → Edit layout**. Pick Main, Left or TV. Add a widget, drag it into place and resize it with the corner handle.
4. To keep just the four-square Start launcher in the app group, switch on **Settings → Bar → App buttons → Home only**. Switching it off restores the previous app and Start settings.
5. In **Settings → Weather and accounts → GitHub**, enter your username and press Enter. Pick **Commits**, **Added**, **Removed**, **Changed** or **Net** in the widget. [Read about private access and coverage](EMBER.md#github-activity).

Quitting restores the Windows taskbar. If recovery is needed, run `Smooth-Ember.exe --restore`. Ember keeps a separate profile in `%LOCALAPPDATA%\Smooth-Ember`. On first launch it can import your existing Smooth preferences.

## Features

- **Personal layouts** with 12 widget types, multiple clocks, individual colours and sizes, undo and reset. The TV starts with a static background.
- **Media** with album art from the Windows media session and an option to hide the player when playback stops.
- **GitHub activity** with a shared daily metric, local dates, a 24-week heatmap and branch history across repositories and forks. Matching GitHub CLI sign-in enables private activity where permitted.
- **System readings** for CPU, memory, storage and network traffic. GPU readings require an NVIDIA driver with NVML.
- **AI limits** for supported providers, including Codex, Claude, Cursor and Grok Bot. Availability depends on provider data and settings. The optional Cursor sign-in uses WebView2. [How readings and local data work](EMBER.md#usage-readings-and-privacy).
- **Desktop effects** with a moving accent light and optional mist. Motion pauses on covered displays. No Wallpaper Engine installation is required.

## Build from source

Use a Windows x64 machine with stable Rust for MSVC, Visual Studio C++ Build Tools and the Windows SDK. The application builds to `target\release\smooth.exe`.

```powershell
cargo build --locked --release -p smooth-shell
cargo test --locked --workspace --profile fast
node --test crates/shell/src/connection/usage.test.cjs
```

Node.js is only needed for the JavaScript tests. The [setup guide](EMBER.md#verification-and-source) includes native rendering diagnostics.

## Credits and licensing

Ember is an independent fork based on [Smooth 0.6.0 at f8599a8](https://github.com/fursonek/smooth/tree/f8599a83c7216d11eca02cb884f4af203839281f). The `ember` branch contains this project. The `main` branch preserves the upstream snapshot from the fork date.

The application is licensed under [GPL-3.0-only](LICENSE). The motion, shapes and compose crates retain their MIT or Apache-2.0 licences. Weather data is provided by [Open-Meteo](https://open-meteo.com/) under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
