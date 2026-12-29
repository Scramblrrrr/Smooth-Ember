//! Style native folder frames only. Explorer owns the XAML command bar and
//! file list. A DWM backdrop shows through areas it leaves transparent.
use crate::state::State;
use smooth_core::{
    color::{Color, Palette},
    config::Glass,
};
use smooth_platform::util::hwnd;
use std::collections::HashMap;
use windows::Win32::{
    Foundation::*,
    Graphics::Dwm::*,
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        WindowsAndMessaging::*,
    },
};

#[derive(Default)]
pub struct Explorer {
    old: HashMap<(isize, i32), Change>,
}
struct Change {
    pid: u32,
    initial: u32,
    ours: u32,
    write_only: bool,
}

fn folder(h: HWND) -> Option<u32> {
    unsafe {
        let mut cls = [0u16; 64];
        let n = GetClassNameW(h, &mut cls) as usize;
        if !cls[..n].iter().copied().eq("CabinetWClass".encode_utf16()) {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

fn high_contrast() -> bool {
    let mut hc = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, Some(&mut hc as *mut _ as _), Default::default()).is_err() || hc.dwFlags.contains(HCF_HIGHCONTRASTON) }
}

fn read(h: HWND, attr: DWMWINDOWATTRIBUTE) -> Option<u32> {
    let mut v = 0u32;
    unsafe { DwmGetWindowAttribute(h, attr, &mut v as *mut _ as _, 4).ok().map(|_| v) }
}
fn apply(h: HWND, attr: DWMWINDOWATTRIBUTE, v: u32) -> bool {
    unsafe { DwmSetWindowAttribute(h, attr, &v as *const _ as _, 4).is_ok() }
}

fn colorref(c: Color) -> u32 {
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    byte(c.r) | (byte(c.g) << 8) | (byte(c.b) << 16)
}

fn style(p: &Palette, accent: Color, glass: Glass, transparent: bool, active: bool) -> [(DWMWINDOWATTRIBUTE, u32); 6] {
    // Keep inactive folders on the lighter-weight wallpaper material.
    let material = match glass {
        Glass::Solid => DWMSBT_NONE,
        _ if !transparent => DWMSBT_NONE,
        Glass::Live if active => DWMSBT_TRANSIENTWINDOW,
        _ => DWMSBT_TABBEDWINDOW,
    };
    // A fixed caption colour can mask the translucent title bar. Only
    // request a tinted solid caption when transparency is disabled.
    let caption = if material == DWMSBT_NONE { colorref(p.solid.mix(accent, if active { 0.08 + p.tint.0.a * 0.08 } else { 0.04 })) } else { u32::MAX };
    let edge = if active { accent } else { p.solid.mix(p.text, 0.20).mix(accent, 0.20) };
    let text = p.text.mix(accent, if active { 0.18 } else { 0.04 });
    [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, p.dark as u32),
        (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0 as u32),
        (DWMWA_CAPTION_COLOR, caption),
        (DWMWA_SYSTEMBACKDROP_TYPE, material.0 as u32),
        (DWMWA_TEXT_COLOR, colorref(text)),
        (DWMWA_BORDER_COLOR, colorref(edge)),
    ]
}

impl Explorer {
    pub fn reset(&mut self) {
        for ((id, key), change) in self.old.drain() {
            let h = hwnd(id);
            let a = DWMWINDOWATTRIBUTE(key);
            if folder(h) == Some(change.pid) && read(h, a).map_or(change.write_only, |v| v == change.ours) {
                apply(h, a, change.initial);
            }
        }
    }

    fn set(&mut self, id: isize, pid: u32, attr: DWMWINDOWATTRIBUTE, value: u32) {
        let key = (id, attr.0);
        let h = hwnd(id);
        if let Some(change) = self.old.get_mut(&key) {
            if change.ours == value {
                return;
            }
            // A different app may have taken ownership since the last focus change.
            if !change.write_only && read(h, attr) != Some(change.ours) {
                return;
            }
            if apply(h, attr, value) {
                change.ours = value;
            }
            return;
        }
        let before = read(h, attr);
        // Some Windows builds expose DWM colour setters only. Microsoft
        // defines 0xffffffff as restore-system-default for these three.
        let initial = match before {
            Some(v) => v,
            None if [DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR].contains(&attr) => u32::MAX,
            None => return,
        };
        if initial != value && apply(h, attr, value) {
            self.old.insert(key, Change { pid, initial, ours: value, write_only: before.is_none() });
        }
    }

    pub fn sync(&mut self, st: &State) {
        if !st.cfg.look.ember_explorer || high_contrast() {
            self.reset();
            return;
        }
        self.old.retain(|(id, _), change| folder(hwnd(*id)) == Some(change.pid));
        let accent = crate::ember::accent(st);
        for w in st.wins.iter().filter(|w| !w.minimized && w.exe.rsplit(['/', '\\']).next().is_some_and(|exe| exe.eq_ignore_ascii_case("explorer.exe"))) {
            if folder(hwnd(w.hwnd)) != Some(w.pid) {
                continue;
            }
            for (attr, value) in style(&st.pal, accent, st.cfg.look.glass, st.look.transparency, w.hwnd == st.active) {
                self.set(w.hwnd, w.pid, attr, value);
            }
        }
    }
}
impl Drop for Explorer {
    fn drop(&mut self) {
        self.reset()
    }
}

// Only used on our own disposable hidden window.
pub fn probe(h: HWND) -> String {
    let mut results = Vec::new();
    let accent = smooth_core::color::rgb(0xffb678);
    let p = Palette::new(true, accent, 0.6);
    for ((attr, value), name) in style(&p, accent, Glass::Live, true, true).into_iter().zip(["dark", "round", "caption", "acrylic", "text", "accent"]) {
        let before = read(h, attr);
        let ok = apply(h, attr, value);
        let result = match (ok, read(h, attr)) {
            (false, _) => "unsupported",
            (true, None) => "write-only",
            (true, Some(v)) if v == value => "verified",
            _ => "ignored",
        };
        if let Some(v) = before {
            apply(h, attr, v);
        }
        results.push(format!("{name}={result}"))
    }
    results.join(", ")
}

/// A snapshot for the Windows 11 File Explorer Styler "Textual mode" editor.
/// Nested JSON is also YAML. This function never touches Windhawk or Explorer.
/// Selectors: github.com/ramensoftware/windows-11-file-explorer-styling-guide
pub fn preset(st: &State) -> String {
    build_preset(&st.pal, crate::ember::accent(st), st.cfg.look.glass, st.look.transparency)
}

fn build_preset(p: &Palette, accent: Color, glass: Glass, transparent: bool) -> String {
    use serde_json::json;
    let effect = match glass {
        Glass::Solid => "none",
        _ if !transparent => "none",
        Glass::Wallpaper => "micaAlt",
        Glass::Live => "acrylic",
    };
    // Let the Windows app theme keep control of foreground contrast and focus
    // indicators. Tint individual surfaces lightly over one shared backdrop.
    let argb = |alpha: u8, color: Color| format!("#{alpha:02X}{}", &color.hex()[1..]);
    let face = p.tint.0.mix(accent, 0.035);
    let density = (p.tint.0.a * 55.).round() as u8;
    let wash = argb(density, face);
    let pane = argb(density / 2, face);
    let edge = argb(if p.dark { 0x3a } else { 0x28 }, p.text);
    let hover = argb(0x20, accent);
    let press = argb(0x36, accent);
    let ring = argb(0x9c, accent);
    let field = argb(if p.dark { 0x17 } else { 0x34 }, Color::WHITE);
    let selected = format!(
        r#"Fill:=<LinearGradientBrush StartPoint="0,0" EndPoint="0,1"><GradientStop Color="{}" Offset="0"/><GradientStop Color="{}" Offset="0.92"/><GradientStop Color="{}" Offset="1"/></LinearGradientBrush>"#,
        argb(0x49, accent),
        argb(0x22, accent),
        ring
    );
    let mut rules = vec![];
    let mut add = |target: &str, styles: &[&str]| rules.push(json!({"target": target, "styles": styles}));
    add("TabViewItem > Grid#LayoutRoot > Canvas > Microsoft.UI.Xaml.Shapes.Path#SelectedBackgroundPath", &[&selected]);
    add(
        "TabViewItem > Grid#LayoutRoot@CommonStates",
        &[&format!("Background@PointerOver={hover}"), &format!("Background@Pressed={press}"), &format!("Background@PointerOverSelected={hover}"), &format!("Background@PressedSelected={press}")],
    );
    add("Grid#NavigationBarControlGrid", &[&format!("Background={wash}")]);
    add("FileExplorerExtensions.AddressBarControl > Grid#PART_LayoutRoot", &["CornerRadius=12", &format!("Background={field}"), &format!("BorderBrush={edge}"), "BorderThickness=1"]);
    add(
        "AutoSuggestBox#FileExplorerSearchBox > Grid#LayoutRoot > TextBox > Grid@CommonStates > Border#BorderElement",
        &[
            "CornerRadius=12",
            &format!("Background@Normal={field}"),
            &format!("BorderBrush@Normal={edge}"),
            &format!("BorderBrush@PointerOver={ring}"),
            &format!("BorderBrush@Focused={}", accent.hex()),
        ],
    );
    for target in ["FileExplorerExtensions.CommandBarControl_Wave1 > Grid", "Grid#CommandBarControlRootGrid"] {
        add(target, &[&format!("Background={pane}")]);
    }
    add("CommandBar#FileExplorerCommandBar", &["Background=Transparent"]);
    add("AppBarButton > Grid#Root@CommonStates > Border#AppBarButtonInnerBorder", &["CornerRadius=9", &format!("Background@PointerOver={hover}"), &format!("Background@Pressed={press}")]);
    for target in ["Grid#DetailsViewControlRootGrid", "Grid#HomeViewRootGrid", "FileExplorerExtensions.GalleryViewControl#GalleryViewControl > Grid"] {
        add(target, &[&format!("Background={pane}")]);
    }
    add("FileExplorerExtensions.GalleryViewControl#GalleryViewControl > Grid > Grid#GalleryRootGrid", &["Background=Transparent"]);
    serde_json::to_string_pretty(&json!({
        "theme": "",
        "backgroundTranslucentEffect": effect,
        "backgroundTranslucentEffectRegion": "",
        "controlStyles": rules,
    }))
    .expect("JSON values contain only strings, arrays and objects")
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::color::rgb;
    #[test]
    fn frame_follows_focus_and_transparency() {
        let accent = rgb(0xffb678);
        for dark in [false, true] {
            let p = Palette::new(dark, accent, 0.6);
            let active = style(&p, accent, Glass::Live, true, true);
            let inactive = style(&p, accent, Glass::Live, true, false);
            assert_eq!(active[0].1, dark as u32);
            assert_eq!(active[2].1, u32::MAX);
            assert_eq!(active[3].1, DWMSBT_TRANSIENTWINDOW.0 as u32);
            assert_eq!(inactive[3].1, DWMSBT_TABBEDWINDOW.0 as u32);
            assert_eq!(active[5].1, 0x78b6ff);
            assert_ne!(active[5], inactive[5]);
            assert_eq!(style(&p, accent, Glass::Wallpaper, true, true)[3], inactive[3]);
            let solid = style(&p, accent, Glass::Solid, true, true);
            assert_eq!(solid, style(&p, accent, Glass::Live, false, true));
            assert_eq!(solid[3].1, DWMSBT_NONE.0 as u32);
            assert_ne!(solid[2].1, u32::MAX);
        }
    }
    #[test]
    fn preset_is_nested_and_preserves_controls() {
        let accent = rgb(0xffb678);
        let dark = Palette::new(true, accent, 0.6);
        let light = Palette::new(false, accent, 0.6);
        let sample = build_preset(&dark, accent, Glass::Live, true);
        assert_ne!(sample, build_preset(&light, accent, Glass::Live, true));
        assert_ne!(sample, build_preset(&Palette::new(true, accent, 0.9), accent, Glass::Live, true));
        assert!(sample.contains("ffb678"));
        assert!(!sample.contains("Visibility="));
        assert!(!sample.contains("IsHitTestVisible"));
        let parsed: serde_json::Value = serde_json::from_str(&sample).unwrap();
        assert_eq!(parsed["backgroundTranslucentEffect"], "acrylic");
        assert_eq!(parsed["backgroundTranslucentEffectRegion"], "");
        let rules = parsed["controlStyles"].as_array().unwrap();
        assert!(rules.len() >= 10);
        for rule in rules {
            let target = rule["target"].as_str().unwrap();
            assert!(!target.is_empty());
            let styles = rule["styles"].as_array().unwrap();
            assert!(!styles.is_empty());
            for value in styles {
                let (property, value) = value.as_str().unwrap().split_once('=').unwrap();
                assert!(!property.is_empty() && !value.is_empty());
                if property.contains('@') {
                    assert!(target.contains("@CommonStates"));
                }
            }
        }
        for (glass, enabled, expected) in [(Glass::Live, false, "none"), (Glass::Solid, true, "none"), (Glass::Wallpaper, true, "micaAlt")] {
            let doc: serde_json::Value = serde_json::from_str(&build_preset(&dark, accent, glass, enabled)).unwrap();
            assert_eq!(doc["backgroundTranslucentEffect"], expected);
        }
    }
}
