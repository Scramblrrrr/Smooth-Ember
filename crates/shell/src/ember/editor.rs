//! Settings-only editor. Dragging repaints the preview. A completed gesture makes
//! one undo entry and one configuration change, with no desktop input hooks.
use super::*;
use crate::{
    app::App,
    state::{Act, Page},
    ui::{g, Kind, Ui},
    views::topic,
};
use smooth_core::{
    config::{DesktopLayout, Edge},
    Rect,
};
use std::cell::OnceCell;

const SCREENS: [Role; 3] = [Role::Main, Role::Left, Role::Tv];
const LIBRARY: [(W, char, &str); 12] = [
    (W::Clock, g::CLOCK, "Clock"),
    (W::Date, g::CALENDAR, "Date"),
    (W::Weather, g::SUN, "Weather"),
    (W::Player, g::HEADPHONES, "Media"),
    (W::Calendar, g::CALENDAR, "Calendar"),
    (W::Usage, g::BOLT, "AI limits"),
    (W::Github, g::CODE, "GitHub"),
    (W::System, g::SPEED, "PC stats"),
    (W::Cpu, g::CPU, "CPU"),
    (W::Gpu, g::SCREEN, "GPU"),
    (W::Ram, g::MEMORY, "RAM"),
    (W::Disk, g::DISK, "Disk"),
];
fn label_for(kind: W) -> &'static str {
    LIBRARY.iter().find(|v| v.0 == kind).map_or("Widget", |v| v.2)
}

#[derive(Default)]
pub struct Editor {
    pub screen: usize,
    pub selected: usize,
    pub preview: Option<Placement>,
    history: Vec<(usize, usize, DesktopLayout)>,
    walls: [OnceCell<Option<Rc<Bitmap>>>; 2],
}
#[derive(Clone, Copy)]
pub enum Action {
    Display(usize),
    Select(usize),
    Change(Placement),
    Add(W),
    Remove,
    Raise,
    Reset,
    Undo,
}
pub struct Drag {
    start: Placement,
    x: f32,
    y: f32,
    zoom: f32,
    resize: bool,
}
impl Drag {
    pub fn at(&self, x: f32, y: f32) -> Placement {
        let mut v = self.start;
        let (dx, dy) = (x - self.x, y - self.y);
        if dx.abs() < 0.5 && dy.abs() < 0.5 {
            return v;
        }
        if self.resize {
            // Project the pointer onto the diagonal, keeping the top left fixed.
            let (w, h) = widgets::size(v);
            let (r, _) = widgets::bounds(v, 1920., 1080.);
            let delta = (dx * w + dy * h) / (w * w + h * h) / self.zoom;
            let room = ((1920. - r.x) / w).min((1080. - r.y) / h);
            let scale = (v.scale as f32 + delta * 100.).round().min((room * 100.).floor());
            v.scale = (scale as u16).clamp(40, v.max_scale());
            v.x = (r.x + w * v.scale as f32 / 200.).round() as i32;
            v.y = (r.y + h * v.scale as f32 / 200.).round() as i32;
            return widgets::constrain(v);
        }
        let snap = |pos: i32, center: i32| if (pos - center).abs() <= 12 { center } else { pos };
        v.x = snap(v.x + (dx / self.zoom).round() as i32, 960);
        v.y = snap(v.y + (dy / self.zoom).round() as i32, 540);
        widgets::constrain(v)
    }
}
fn insert(items: &[Placement], kind: W) -> Placement {
    // Prefer a free spot near the middle, then the least occupied space.
    let mut best = (f32::INFINITY, Placement::default());
    for y in 0..=8 {
        for x in 0..=14 {
            let v = widgets::constrain(Placement { kind, x: 120 + x * 120, y: 108 + y * 108, ..Placement::default() });
            let (a, _) = widgets::bounds(v, 1920., 1080.);
            let mut score = (a.cx() - 960.).hypot(a.cy() - 540.);
            for other in items {
                let (b, _) = widgets::bounds(*other, 1920., 1080.);
                let dx = (a.right().min(b.right()) - a.x.max(b.x) + 22.).max(0.);
                let dy = (a.bottom().min(b.bottom()) - a.y.max(b.y) + 22.).max(0.);
                score += dx * dy * 5.;
            }
            if score < best.0 {
                best = (score, v)
            }
        }
    }
    best.1
}
impl Editor {
    fn side(&self) -> Role {
        SCREENS[self.screen]
    }
    pub fn drag(&self, cfg: &Config, x: f32, y: f32, zoom: f32, resize: bool) -> Option<Drag> {
        let start = *self.side().items(cfg).get(self.selected)?;
        Some(Drag { start, x, y, zoom, resize })
    }
    fn apply(&mut self, cfg: &Config, action: Action) -> Option<DesktopLayout> {
        self.preview = None;
        let mut layout = cfg.desktop.clone();
        let mut items = self.side().items(cfg);
        let before = (self.screen, self.selected);
        match action {
            Action::Display(n) => {
                self.screen = n.min(2);
                self.selected = 0;
                return None;
            }
            Action::Select(i) => {
                self.selected = i.min(items.len().saturating_sub(1));
                return None;
            }
            Action::Undo => {
                let (screen, selected, old) = self.history.pop()?;
                self.screen = screen;
                self.selected = selected;
                return Some(old);
            }
            Action::Reset => {
                self.selected = 0;
            }
            Action::Change(v) => {
                let target = items.get_mut(self.selected)?;
                let v = widgets::constrain(v);
                if *target == v {
                    return None;
                }
                *target = v;
            }
            Action::Add(kind) => {
                if items.len() >= Placement::MAX_COUNT {
                    return None;
                }
                self.selected = items.len();
                items.push(insert(&items, kind));
            }
            Action::Remove => {
                items.get(self.selected)?;
                items.remove(self.selected);
                self.selected = self.selected.min(items.len().saturating_sub(1));
            }
            Action::Raise => {
                items.get(self.selected)?;
                let item = items.remove(self.selected);
                self.selected = items.len();
                items.push(item);
            }
        }
        *self.side().slot(&mut layout) = (!matches!(action, Action::Reset)).then_some(items);
        if layout == cfg.desktop {
            return None;
        }
        if self.history.len() >= 40 {
            self.history.remove(0);
        }
        self.history.push((before.0, before.1, cfg.desktop.clone()));
        Some(layout)
    }
}
impl App {
    pub(crate) fn arrange(&mut self, action: Action) {
        if let Some(layout) = self.st.editor.apply(&self.st.cfg, action) {
            self.set(|c| c.desktop = layout);
        }
        self.dirty |= topic::VIEW;
    }
}
fn change(v: Placement) -> Act {
    Act::Arrange(Action::Change(v))
}
fn step(ui: &mut Ui, r: Rect, title: &str, value: &str, minus: Placement, plus: Placement) {
    let c = ui.c;
    let mut row = r.inset(0., 1.);
    let inc = row.cut_right(28.);
    let val = row.cut_right(60.);
    let dec = row.cut_right(28.);
    ui.text(title, row, 12.5, 450, c.dim);
    ui.center(value, val, 12.5, 600, c.text);
    for (b, s, v) in [(inc, "+", plus), (dec, "−", minus)] {
        ui.p.fill(b, 9., c.track);
        ui.center(s, b, 16., 500, c.text);
        ui.spot(b, &format!("{title} {s}"), 9., change(v));
    }
}
pub fn draw(ui: &mut Ui) {
    let st = ui.st;
    let e = &st.editor;
    let c = ui.c;
    let mut a = ui.p.area().inset(20., 16.);
    let mut head = a.cut_top(38.);
    ui.text("Arrange widgets", head.cut_left(194.), 19., 600, c.text);
    ui.button(head.cut_right(76.), None, "Done", Kind::Primary, Act::Open(What::Settings(Page::Ember)));
    head.cut_right(8.);
    ui.button(head.cut_right(80.), Some(g::REFRESH), "Reset", Kind::Normal, Act::Arrange(Action::Reset)).tip = Some("Restore this display’s default layout".into());
    if !e.history.is_empty() {
        ui.button(head.cut_right(68.), None, "Undo", Kind::Quiet, Act::Arrange(Action::Undo));
    }
    ui.segments(
        head.cut_left(292.),
        &[
            ("Main".into(), e.screen == 0, Act::Arrange(Action::Display(0))),
            ("Left".into(), e.screen == 1, Act::Arrange(Action::Display(1))),
            ("TV".into(), e.screen == 2, Act::Arrange(Action::Display(2))),
        ],
    );
    a.cut_top(16.);
    let panel = a.cut_right(226.);
    a.cut_right(16.);
    let side = e.side();
    let mut items = side.items(&st.cfg);
    if let (Some(temp), Some(v)) = (e.preview, items.get_mut(e.selected)) {
        *v = temp
    }
    let zoom = (a.w / 1920.).min((a.h - 168.) / 1080.).max(0.05);
    let area = a.cut_top(1080. * zoom).center(1920. * zoom, 1080. * zoom);
    let wallpaper = e.walls[usize::from(side == Role::Left)].get_or_init(|| paper(side, 960).ok());
    ui.p.fill(area, 12., rgb(0x151517));
    if !st.cfg.look.ember_overlay {
        if let Some(b) = wallpaper {
            ui.p.image(b, area, 12., 1.)
        }
    }
    ui.p.stroke(area, 12., 1., c.line);
    if side == Role::Main || st.cfg.bar.all_screens {
        let y = if st.cfg.bar.edge == Edge::Top { area.y + 9. } else { area.bottom() - 9. };
        ui.p.fill(rect(area.cx() - area.w * 0.32, y - 2., area.w * 0.64, 4.), 2., Color::WHITE.alpha(0.14));
    }
    if e.preview.is_some() {
        ui.p.fill(rect(area.cx() - 0.5, area.y, 1., area.h), 0., c.accent.alpha(0.5));
        ui.p.fill(rect(area.x, area.cy() - 0.5, area.w, 1.), 0., c.accent.alpha(0.5));
    }
    let mut outline = None;
    for (i, &v) in items.iter().enumerate() {
        let r = composite(ui.p, st, v, area);
        if i == e.selected {
            outline = Some(r)
        }
        ui.spot(r, label_for(v.kind), 7., Act::MoveWidget(i, zoom, false)).glow = None;
    }
    if let Some(r) = outline {
        ui.p.stroke(r.inset(-2., -2.), 7., 1.5, c.accent);
        let handle = rect(r.right() - 7., r.bottom() - 7., 15., 15.);
        ui.p.circle(handle.cx(), handle.cy(), 5., c.on_accent);
        ui.p.circle(handle.cx(), handle.cy(), 3.5, c.accent);
        ui.spot(handle, "Drag to resize", 6., Act::MoveWidget(e.selected, zoom, true)).glow = None;
    }
    if items.is_empty() {
        ui.center("Add a widget below", area, 16., 500, Color::WHITE.alpha(0.82));
    }
    let mut line = a.cut_top(41.);
    ui.text("Add widgets", line.cut_left(110.), 14., 600, c.text);
    let hint = if !st.cfg.look.ember_desktop {
        "Enable Desktop background to see your changes"
    } else if items.len() >= Placement::MAX_COUNT {
        "Remove a widget to add another"
    } else if items.iter().any(|v| v.kind == W::Player) && st.cfg.look.ember_music == 3 {
        "Media is off. Select the player to change visibility."
    } else if items.iter().any(|v| v.kind == W::Player && !widgets::shown(st, *v)) {
        "Media appears here even when idle"
    } else if items.iter().any(|v| v.kind == W::Weather) && st.cfg.weather.town.is_none() {
        "Choose a location in Weather and accounts"
    } else {
        "Drag to move or resize   ·   Saves automatically"
    };
    ui.right(hint, line, 12., 400, c.dim);
    let row = (a.h / 3.).min(44.);
    for group in LIBRARY.chunks(4) {
        for (&(kind, icon, title), r) in group.iter().zip(a.cut_top(row).inset(0., 3.).columns(4, 7.)) {
            ui.p.fill(r, 11., c.card);
            let mut inner = r.inset(11., 0.);
            ui.p.icon(icon, inner.cut_left(19.), 15., c.accent);
            inner.cut_left(7.);
            if items.len() < Placement::MAX_COUNT {
                ui.p.icon(g::ADD, inner.cut_right(14.), 11., c.dim);
                ui.spot(r, &format!("Add {title}"), 11., Act::Arrange(Action::Add(kind)));
            }
            ui.text(title, inner, 12.5, 500, c.text);
        }
    }
    ui.card(panel);
    let mut q = panel.inset(14., 12.);
    let Some(&v) = items.get(e.selected) else {
        ui.empty(q, g::SCREEN, "Empty display", "Choose a widget to get started.");
        return;
    };
    let mut sel = q.cut_top(32.);
    if items.len() > 1 {
        let n = items.len();
        ui.icon_button(sel.cut_right(27.), g::RIGHT, "Next widget", Act::Arrange(Action::Select((e.selected + 1) % n)));
        ui.center(&format!("{} / {n}", e.selected + 1), sel.cut_right(42.), 11.5, 500, c.dim);
        ui.icon_button(sel.cut_right(27.), g::LEFT, "Previous widget", Act::Arrange(Action::Select((e.selected + n - 1) % n)));
    }
    ui.text(label_for(v.kind), sel, 16., 600, c.text);
    q.cut_top(9.);
    let mut foot = q.cut_bottom(36.);
    ui.button(foot.cut_right(99.), Some(g::DELETE), "Remove", Kind::Normal, Act::Arrange(Action::Remove));
    if e.selected + 1 < items.len() {
        ui.button(foot.cut_left(93.), None, "To front", Kind::Quiet, Act::Arrange(Action::Raise));
    }
    let rh = (q.h / 12.).min(36.);
    step(ui, q.cut_top(rh), "Size", &format!("{}%", v.scale), Placement { scale: v.scale - 5, ..v }, Placement { scale: v.scale + 5, ..v });
    step(ui, q.cut_top(rh), "X", &v.x.to_string(), Placement { x: v.x - 1, ..v }, Placement { x: v.x + 1, ..v });
    step(ui, q.cut_top(rh), "Y", &v.y.to_string(), Placement { y: v.y - 1, ..v }, Placement { y: v.y + 1, ..v });
    q.cut_top(6.);
    ui.text("Accent", q.cut_top(24.), 12.5, 500, c.dim);
    for (i, r) in q.cut_top(34.).columns(6, 3.).into_iter().enumerate() {
        ui.p.circle(r.cx(), r.cy(), 9., widgets::color(st, i as u8));
        if v.accent as usize == i {
            ui.p.arc(r.cx(), r.cy(), 12.5, 1.5, 0., 1., c.text)
        }
        ui.spot(r, ["Theme", "Peach", "White", "Mint", "Blue", "Lilac"][i], 10., change(Placement { accent: i as u8, ..v }));
    }
    q.cut_top(9.);
    if v.kind == W::Clock {
        ui.text("Clock face", q.cut_top(24.), 12.5, 500, c.dim);
        ui.segments(
            q.cut_top(rh),
            &[
                ("Thin".into(), v.style == 0, change(Placement { style: 0, ..v })),
                ("Bold".into(), v.style == 1, change(Placement { style: 1, ..v })),
                ("Dial".into(), v.style == 2, change(Placement { style: 2, ..v })),
            ],
        );
        q.cut_top(6.);
        if v.style != 2 {
            ui.segments(
                q.cut_top(rh),
                &[
                    ("Auto".into(), v.format == 0, change(Placement { format: 0, ..v })),
                    ("24 h".into(), v.format == 1, change(Placement { format: 1, ..v })),
                    ("12 h".into(), v.format == 2, change(Placement { format: 2, ..v })),
                ],
            );
        } else {
            tint(ui, q.cut_top(rh), v)
        }
        q.cut_top(7.);
        let offset = v.offset_minutes.unsigned_abs();
        let difference = if offset == 0 { "Local".into() } else { format!("{}{}:{:02}", if v.offset_minutes < 0 { "−" } else { "+" }, offset / 60, offset % 60) };
        step(ui, q.cut_top(rh), "Offset", &difference, Placement { offset_minutes: v.offset_minutes - 30, ..v }, Placement { offset_minutes: v.offset_minutes + 30, ..v });
        let date = q.cut_top(rh);
        ui.text("Show date", date, 12.5, 450, c.text);
        ui.toggle(date, 0., 10., v.date, "Show date", change(Placement { date: !v.date, ..v }));
    } else if !matches!(v.kind, W::Weather | W::Date) {
        tint(ui, q.cut_top(rh), v);
        q.cut_top(12.);
        if v.kind == W::Player {
            ui.text("Media on all displays", q.cut_top(26.), 12.5, 500, c.dim);
            let m = st.cfg.look.ember_music;
            let mode = |n| Act::Set(Rc::new(move |c| c.look.ember_music = n));
            ui.segments(q.cut_top(rh), &[("Playing".into(), m == 0, mode(0)), ("Paused too".into(), m == 1, mode(1))]);
            q.cut_top(4.);
            ui.segments(q.cut_top(rh), &[("Always".into(), m == 2, mode(2)), ("Off".into(), m == 3, mode(3))]);
            let art = q.cut_top(rh);
            ui.text("Artwork", art, 12.5, 450, c.text);
            ui.toggle(art, 0., 10., st.cfg.look.ember_artwork, "Artwork", Act::Set(Rc::new(|c| c.look.ember_artwork ^= true)));
        }
    }
}
fn tint(ui: &mut Ui, r: Rect, v: Placement) {
    step(ui, r, "Glass tint", &format!("{:+}%", v.tint), Placement { tint: v.tint - 5, ..v }, Placement { tint: v.tint + 5, ..v });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adding_dragging_and_undo_keep_other_screens_untouched() {
        let mut cfg = Config::default();
        cfg.look.ember_clock = false;
        cfg.look.ember_size = 2;
        let original = Role::Main.items(&cfg);
        assert!(original.iter().all(|v| v.kind != W::Clock && v.scale == 113));
        let mut e = Editor::default();
        assert!(e.apply(&cfg, Action::Display(2)).is_none());
        assert!(Role::Tv.items(&cfg).is_empty());
        cfg.desktop = e.apply(&cfg, Action::Add(W::Clock)).unwrap();
        let drag = e.drag(&cfg, 80., 80., 0.25, false).unwrap();
        let start = drag.at(80., 80.);
        assert!(e.apply(&cfg, Action::Change(start)).is_none());
        let moved = drag.at(130., 130.);
        assert_eq!((moved.x, moved.y), (start.x + 200, start.y + 200));
        assert_eq!(drag.at(82., 82.).x, 960);
        assert_eq!(drag.at(-500., -700.).x, 300);
        cfg.desktop = e.apply(&cfg, Action::Change(moved)).unwrap();
        cfg.desktop = e.apply(&cfg, Action::Add(W::Clock)).unwrap();
        assert_eq!(Role::Tv.items(&cfg).len(), 2);
        e.apply(&cfg, Action::Select(0));
        cfg.desktop = e.apply(&cfg, Action::Raise).unwrap();
        assert_eq!(Role::Tv.items(&cfg)[1], moved);
        cfg.desktop = e.apply(&cfg, Action::Remove).unwrap();
        cfg.desktop = e.apply(&cfg, Action::Reset).unwrap();
        assert!(cfg.desktop.tv.is_none());
        cfg.desktop = e.apply(&cfg, Action::Undo).unwrap();
        assert_eq!(Role::Tv.items(&cfg).len(), 1);
        assert_eq!(Role::Main.items(&cfg), original);
        assert!(cfg.desktop.left.is_none());
        cfg.desktop = e.apply(&cfg, Action::Remove).unwrap();
        assert_eq!(cfg.desktop.tv, Some(vec![]));
    }
    #[test]
    fn resize_stays_anchored_and_is_resolution_independent() {
        let mut cfg = Config::default();
        cfg.desktop.main = Some(vec![Placement::default()]);
        let e = Editor::default();
        let drag = e.drag(&cfg, 0., 0., 0.5, true).unwrap();
        let big = drag.at(150., 66.);
        assert_eq!(big.scale, 150);
        let (r, _) = widgets::bounds(big, 1920., 1080.);
        assert_eq!((r.x, r.y), (660., 408.));
        let (tv, k) = widgets::bounds(big, 3840., 2160.);
        assert_eq!(k, 3.);
        assert_eq!((tv.x, tv.y, tv.w, tv.h), (2. * r.x, 2. * r.y, 2. * r.w, 2. * r.h));
        assert_eq!(drag.at(-800., -800.).scale, 40);
        for (kind, _, _) in LIBRARY {
            for (x, y) in [(-500, -80), (10000, 6000)] {
                let v = widgets::constrain(Placement { kind, x, y, scale: 999, ..Placement::default() });
                let (r, _) = widgets::bounds(v, 1920., 1080.);
                assert!(r.x >= 0. && r.y >= 0. && r.right() <= 1920. && r.bottom() <= 1080.);
            }
        }
    }
    #[test]
    fn custom_layout_drives_feed_demand_and_can_be_empty() {
        let mut cfg = Config::default();
        cfg.look.ember_activity = false;
        cfg.look.ember_usage = false;
        assert!(!widgets::has(&cfg, W::Github));
        let mut e = Editor::default();
        cfg.desktop = e.apply(&cfg, Action::Add(W::Github)).unwrap();
        assert!(widgets::has(&cfg, W::Github));
        cfg.desktop.main = Some(vec![]);
        assert!(!widgets::has(&cfg, W::Github));
        assert!(Role::Main.items(&cfg).is_empty());
        cfg.desktop = e.apply(&cfg, Action::Reset).unwrap();
        assert!(!Role::Main.items(&cfg).is_empty());
    }
}
