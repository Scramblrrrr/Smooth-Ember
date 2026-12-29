# Smooth Ember · Build 6

A native Windows 11 x64 desktop and dock based on Smooth 0.6.0. The built-in file browser has been removed. Win+E and your pinned yellow folder open Windows File Explorer. No Wallpaper Engine, separate Ember server or command window is required. Smooth retains its recovery guard.

## Updating from an earlier build

Quit the old copy from **Settings → About → Quit**, extract this build in a new folder and start **Smooth-Ember.exe**. The existing profile is reused. Your original app order, pins and desktop switches are preserved.

### Make room on the bar

Open **Settings → Bar → App buttons** and turn on **Home only**. The four-square Start button stays in place. The app icons and overflow button disappear, freeing space for widgets. Turning the switch off restores the previous **Show pinned apps**, **Show open apps** and **Show Start button** choices. Pins and keyboard shortcuts stay intact. Add GPU, Memory and AI limits under **Bar → Islands**.

### GitHub activity

1. Under **Settings → Weather and accounts → GitHub**, enter your username or profile URL and press Enter. Add GitHub to **Bar → Islands** or place the GitHub widget on a desktop.
2. For private repositories, install [GitHub CLI](https://cli.github.com/) in its default Windows location and run `gh auth login` for github.com with the same account. Grant read access to the repositories you want counted. The widget uses your existing CLI sign-in and sends no token to Ember. To skip the CLI, enable **Public only**.
3. Choose a metric under **Daily activity** or click the GitHub widget on the bar. The bar and desktop follow the same choice. Hover a date to see the daily value. Click the refresh arrow for an immediate check. Automatic checks run about every five minutes while GitHub is enabled.

| Metric | Daily value |
| --- | --- |
| Commits | Unique authored commits, including commits on forks and other branches |
| Added | Lines inserted |
| Removed | Lines deleted |
| Changed | Insertions plus deletions |
| Net | Insertions minus deletions |

Ember groups GitHub commits by author timestamp using the PC's local time zone. A commit with the same SHA on two branches or forks counts once. Only pushed work associated with the selected account counts. These are Git diff totals, including non-code files. A replacement contributes an insertion and a deletion. The streak always counts days with commits and continues through yesterday while today is still open.

**GitHub CLI** checks accessible owned, collaborative and organization repositories plus recent contributions. **Public only** checks indexed public commits, public repositories and forks you own, and branches in public collaborations it discovers. It can miss work on unindexed branches in other people's repositories. Deleted branches, unlinked author emails and inaccessible repositories can leave gaps.

**Partial** indicates a gap such as an API limit or unavailable line statistics. A dash indicates an unknown value. Public line totals load newest first and may need several refreshes. **Stale** means a check failed and the last readings remain visible. History is cached in memory. The widget stores the username and preferences in the local profile and never saves diffs or commit messages.


### Arrange your desktop

1. In **Settings → Ember**, enable **Desktop background** and click **Edit layout** beside Arrange widgets. Main, Left and TV have separate layouts. You can design the TV screen while it is disconnected.
2. Choose a widget from the grid, then drag it in the preview. Drag the small corner dot to resize. The X and Y controls move the centre in single steps in a 1920 × 1080 reference frame. On a 4K TV each step is two pixels. Size and location scale with the screen.
3. Choose a clock face, 12 or 24 hours for digital clocks, date visibility and a fixed offset from the PC’s local time in 30-minute steps. Add another clock for a second time. Fixed offsets do not track changes to daylight saving time in other regions.
4. Use the colour swatches and glass tint where available. The first swatch follows Appearance. The player can inherit its accent from the album cover. Its visibility and artwork switches apply across all displays. The preview keeps idle media editable. The desktop follows the chosen playback mode.
5. The arrows beside the widget name select overlapping items. **To front** raises the selection. **Remove** affects only the selected item. Up to 20 widgets fit in each layout. Changes save automatically. **Undo** steps back through recent layout edits during this session. **Reset** restores one display’s default arrangement. **Done** returns to Ember settings.

Each widget has a native-resolution surface. Moving a widget reuses its surface, and changing stats no longer repaints the calendar or player. Media updates on playback changes. The player uses up to 512 × 512 source pixels when Windows makes them available. An app that provides a small thumbnail or no artwork limits the available detail. Playback controls remain on the dock.

## Updating from Build 3

This build fixes the Cursor window startup failure (0x80010106). Quit the running copy from Settings → About → Quit before opening this one. Keep your existing profile. Under Settings → AI limits → Cursor dashboard choose **Connect**. If you only see a Grok Bot reading after connecting, use **Sign in again**. A successful Cursor connection shows both model categories when supplied by your plan.

## Start here

1. Extract this ZIP to a new folder. Quit the previous preview and stock Smooth from Settings → About → Quit. Starting a second copy with the same profile opens the old version's settings. Pause Wallpaper Engine and quit any previous standalone Ember helper.
2. Launch Smooth-Ember.exe normally. This is an unsigned local build. Leave security protections enabled. No install command or elevation is required.
3. Right-click the dock and open Settings. In General, **Replace the taskbar** hides the Windows taskbar. In Bar, **Hide by itself** controls the Smooth dock. Move your pointer to the chosen edge to reveal it.
4. In Ember, enable **Desktop background** and turn **Keep my wallpaper** off to see the full dark ripple. Set the accent and glass under Appearance. Existing Ember settings take priority. The first run copies the stock Smooth theme into a separate profile.
5. Quit via Settings → About → Quit to restore the Windows taskbar. To switch back, quit Ember before starting stock Smooth. After an abnormal exit, run `.\Smooth-Ember.exe --restore` from the extracted folder. The optional `--try` launch argument leaves Explorer styling, taskbar and system shortcuts alone.

## Quick setup

| Feature | Where to find it | What changes |
| --- | --- | --- |
| GPU | Settings → Bar → Islands → GPU | Adds an NVIDIA usage gauge next to Memory. Click for temperature and load. Drag the island to move it. |
| Explorer | Settings → Ember → File Explorer glass | Requests a matching frame, accent border, rounded corners and backdrop. Open a folder with the Windows File Explorer button. |
| Light and mist | Settings → Ember | Toggle Moving ripple light and Mist trail separately. Light speed has three settings. |
| Music | Settings → Ember → Media visibility → Playing | Hides the card on pause or stop. Paused too, Always and Off are also available. The Home panel has its own player. |
| Cursor | Settings → AI limits → Cursor dashboard → Connect | Sign in once in Ember's dedicated Cursor window. See the two model pools in the AI limits popup. |
| Grok Bot | Settings → AI limits → Grok Bot | Reads the desktop app's weekly quota cache. Open the Grok Bot account menu to prompt the app to refresh its displayed usage. |
| Codex | Settings → AI limits → Codex | Checks recent local usage events every ten seconds when visible. Click the AI island to request an immediate check. |

## Windows File Explorer

The frame follows the active window and your current look. Live glass requests acrylic on the active folder. Inactive windows use a quieter backdrop. Disabling transparency uses solid colours. New profiles enable this feature. For existing profiles, check **File Explorer glass**. Turning it off or quitting releases frame styling. High contrast disables the effect. Closing and reopening a folder clears per-window styling if a colour lingers.

Windows controls the inside of Explorer. For matching tabs, address and search fields, hover states and the command bar, the package includes an optional Windhawk preset. The preset needs the **Windows 11 File Explorer Styler** mod. Ember does not install or enable third-party mods, restart Explorer, replace the shell or redirect file associations.

1. If you choose to use the mod, first save a copy of any existing Styler settings. Turn off Ember's **File Explorer glass** while the mod controls the backdrop.
2. In Settings → Ember → Explorer interior, select **Copy preset** for a snapshot of your current accent and glass. Alternatively, copy the contents of Ember-Explorer.json for the included charcoal and orange theme.
3. In Windhawk → Windows 11 File Explorer Styler → Settings → Textual mode, paste the preset and choose **Save settings**. Reopen a folder. For a new accent, copy the preset again.
4. To undo the interior theme, restore your previous Styler settings or disable the mod. The preset is separate from Ember and can remain active after Ember exits.

Windows updates can change which surfaces accept effects. The file list, in particular, may remain opaque. See the [Explorer styling guide](https://github.com/ramensoftware/windows-11-file-explorer-styling-guide).

## Display and power

- By default the primary display shows date, time, weather and media. The left display shows a calendar, weekly Codex usage, Cursor and Grok Bot summaries, GitHub and system counters. The TV on the right has a static background. Configure dock monitors separately under Bar.
- The Windows compositor moves a narrow light along three masks computed when a desktop surface is created. The masks include soft streaks of mist along the ridges. The desktop has no software animation timer. A covered or maximized display pauses motion at the next coverage check, normally within two seconds. Windows animation preferences are respected.
- The GPU gauge and desktop monitor share one sampling thread. A visible GPU island or open popup can continue sampling while the desktop is covered. The counter needs NVML from the NVIDIA driver and displays the first NVIDIA device. Missing sensors show an unavailable status.
- Desktop widgets are click-through. Use the dock for controls. Apple Music and other players must publish a Windows media session. Weather and accounts controls the location and GitHub username. See [GitHub activity](#github-activity) for sign-in and coverage. Weather needs an internet connection and uses [Open-Meteo](https://open-meteo.com/) data under CC BY 4.0.
- If placement fails, try Settings → Ember → Desktop surfaces → Reload. Compatibility mode uses a nonactivating window that may cover icons or disappear with Show Desktop. Turn it off to retry placement behind icons. The display count reports created surfaces.
- The profile at `%LOCALAPPDATA%\Smooth-Ember` contains config.toml and diagnostics. For placement problems check ember-host.txt, ember-fallback.txt and ember-error.txt. SMOOTH_HOME can override this directory for development. The package includes no personal profile and adds no startup entry or automatic upstream updates.

## Usage readings and privacy

**Codex** shows weekly usage on the desktop. The dock can display the percentage left or used. Local checks slow to once a minute when inactive. An older timestamp means the app has not reported a new usage event. The tracker drops readings from before a sign-in change.

**Cursor** shows Cursor Models and Other Models separately when the service provides both. Their reset follows the plan's billing cycle. A combined weekly allowance replaces these rows only when the service identifies a unified account and supplies a valid weekly reading. A real 0% is preserved. Missing or expired readings do not imply a fresh quota.

**Grok Bot** uses its own weekly percentage. On Windows, Ember looks for the weekly usage slice in `%APPDATA%\Grok Bot\sand-client-persistence`. It opens only matching quota files. The most recent current reading wins. A positive Grok reading below 1% displays as 1% to match the app's whole-percent menu. The local value can age until Grok Bot refreshes it. With multiple local accounts the most recently updated cache may belong to another account.

**Optional dashboard connection** uses the Microsoft Edge WebView2 runtime. Choose the same Cursor account as in the app. Try email sign-in if your login provider blocks embedded windows. The dedicated browser closes after a reading or timeout. Ember does not extract sign-in files or cookies from Cursor, Grok Bot or your regular browser. It asks the signed-in Cursor site for plan and weekly usage. Only numeric usage, date and plan status fields pass to the native tracker. The dashboard interfaces are unofficial and may change.

Once connected, refresh runs roughly every five minutes while a usage view is active. A failed check backs off to 15 minutes. Choose **Refresh** to retry or **Stop** to disable dashboard checks and return to local sources. Stop retains the dedicated browser sign-in. To remove it, stop refresh, quit Ember and remove only the CursorLink subfolder of the Ember profile. Local Grok Bot tracking has a separate switch.

If available, Ember can also read a [grokbot-usage-cli](https://github.com/bcharleson/grokbot-usage-cli) ledger at `%USERPROFILE%\.grokbot-usage\latest.json`. Under AI limits → Something else, enter a local JSON path or HTTPS feed and press Enter. Copy example shows the supported structure. Optional **Show app time if unavailable** displays labelled foreground minutes and is off by default.

Reference implementations consulted include [CodexBar](https://github.com/steipete/CodexBar/blob/main/docs/cursor.md), [AI Quota Usage](https://github.com/briansgithub/ai-quota-usage) and [BrimDeck](https://github.com/MoFeng2223/BrimDeck/blob/main/docs/en-US/privacy.md).

## Verification and source

`.\Smooth-Ember.exe --render ember-check check.png` exercises hidden native surfaces, first paint while covered, pause and resume, a disposable frame, local quotas and system counters. It writes ember-check.txt in the profile. This diagnostic leaves the active taskbar alone. Add the `demo` flag to use example data for the desktop checks and test native resizing, movement, visibility and removal on all three display roles. The `settings-arrange` render accepts `display=left` or `display=tv`. Other render modes such as widget-ai, widget-gpu, settings-ember, ember-main and ember-left use demonstration data. The optional flags `quotas` and `gpu` add example readings. Offscreen checks do not validate an actual web sign-in, the appearance of individual Explorer versions or interactive taskbar replacement.

Based on [Smooth](https://github.com/fursonek/smooth) at f8599a83c7216d11eca02cb884f4af203839281f. Local changes on 2026-12-28 include desktop composition, Explorer frame styling, usage tracking, GPU monitoring, per-display widget editing, Home only, GitHub commit and line metrics, independent app visibility, media rendering, preferences and diagnostics. The source snapshot contains the six crates, build metadata and licenses. It excludes upstream release automation, promotional assets and film tools. GPL-3.0-only. See LICENSE and individual crate notices. No endorsement by upstream or Microsoft.

Build in Source with Rust stable MSVC and Windows SDK using `cargo build --locked --release -p smooth-shell`. The output is `target\release\smooth.exe`. Run `cargo test --locked --profile fast --workspace` for the Rust tests. The dashboard script has offline tests in `node --test crates/shell/src/connection/usage.test.cjs`. The additional Windows integration test uses a hidden WebView2 window, temporary profile and offline data for both login and refresh. Run it with `cargo test --locked --profile fast -p smooth-shell offline_webview_reads_both_cursor_buckets -- --ignored`. This build uses Rust 1.93.0 and the included lockfile.
