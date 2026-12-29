//! Ember is a lower, non-interactive desktop surface. Smooth keeps ownership of
//! the glass dock, audio sessions, calendars, feeds and system sampling.
use crate::{
    layout, render,
    state::{State, What},
    ui::Ctx,
    views, win,
};
use smooth_compose::{Align, Bitmap, Gfx, Layer, Painter, TextStyle};
use smooth_core::{
    color::{rgb, Color},
    config::{Config, DesktopWidget as W, Placement, Units},
    date::Date,
    rect,
};
use smooth_platform::{
    image,
    util::{self, Monitor},
};
use std::{path::Path, rc::Rc};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, WinRT::Composition::ICompositorDesktopInterop},
        UI::WindowsAndMessaging::*,
    },
    UI::Composition::{Desktop::DesktopWindowTarget, *},
};
use windows_numerics::Vector3;

pub(crate) mod editor;
mod player;
mod widgets;
pub(crate) use widgets::has;
pub const UPSTREAM_INSTALL: bool = false;
pub fn profile() {
    if std::env::var_os("SMOOTH_HOME").is_some() {
        return;
    }
    let original = util::data_dir();
    let home = original.with_file_name("Smooth-Ember");
    std::env::set_var("SMOOTH_HOME", &home);
    if home.join("config.toml").exists() {
        return;
    }
    let _ = std::fs::create_dir_all(&home);
    let mut cfg = Config::load(&original.join("config.toml"));
    cfg.general.updates = false;
    cfg.look.ember_explorer = true;
    cfg.general.welcomed = true;
    let _ = cfg.save(&home.join("config.toml"));
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Role {
    Main,
    Left,
    Tv,
}
fn role(primary: bool, x: i32) -> Role {
    if primary {
        Role::Main
    } else if x < 0 {
        Role::Left
    } else {
        Role::Tv
    }
}
pub fn accent(st: &State) -> Color {
    Color::parse(&st.cfg.look.accent).unwrap_or(st.pal.accent)
}
fn paper(side: Role, width: u32) -> Result<Rc<Bitmap>> {
    let mut img = image::decode(include_bytes!("../res/ember.png"), width)?;
    if side == Role::Left {
        for row in img.bgra.chunks_exact_mut(img.w as usize * 4) {
            for i in 0..img.w as usize / 2 {
                for j in 0..4 {
                    row.swap(i * 4 + j, (img.w as usize - 1 - i) * 4 + j)
                }
            }
        }
    }
    Ok(Bitmap::new(img.w, img.h, img.bgra))
}
fn label(p: &Painter, s: &str, x: f32, y: f32, w: f32, size: f32, weight: u16, color: Color, align: Align) {
    p.text(s, rect(x, y - size * 0.85, w, size * 1.7), TextStyle { size, weight, align, color, wrap: false })
}
fn glass(p: &Painter, x: f32, y: f32, w: f32, h: f32, t: f32) {
    let r = rect(x + 1., y + 1., w - 2., h - 2.);
    p.fill_gradient(r, 30., &[(0., rgb(0x414143).alpha(t + 0.11)), (0.55, rgb(0x242427).alpha(t)), (1., rgb(0x28292c).alpha(t + 0.06))], false);
    p.stroke(r, 30., 1., Color::WHITE.alpha(0.22));
    p.fill_gradient(rect(x + 29., y + 1., w - 58., 1.2), 0., &[(0., Color::WHITE.alpha(0.02)), (0.4, Color::WHITE.alpha(0.34)), (1., Color::WHITE.alpha(0.02))], true);
}
fn media(mode: u8, playing: Option<bool>) -> bool {
    match mode {
        0 => playing == Some(true),
        1 => playing.is_some(),
        2 => true,
        _ => false,
    }
}
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEK: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
fn paint_widget(p: &Painter, st: &State, v: Placement, gpu: Option<(u32, u32)>) {
    let cfg = &st.cfg.look;
    let col = widgets::color(st, v.accent);
    let ink = rgb(0xf8f7f6);
    let dim = rgb(0xc2c2c6);
    let tint = (cfg.tint + 0.16 + v.tint as f32 / 100.).clamp(0.18, 0.88);
    let day = st.today();
    let month = MONTHS[day.m.saturating_sub(1).min(11) as usize];
    let text = |s: &str, x, y, w, size, color| label(p, s, x, y, w, size, 450, color, Align::Left);
    let center = |s: &str, x, y, w, size, color| label(p, s, x, y, w, size, 450, color, Align::Center);
    let (x, a, y) = (0., 0., 0.);
    match v.kind {
        W::Clock | W::Date => widgets::clock(p, st, v, ink, col),
        W::Weather => {
            if let (Some(w), Some(t)) = (&st.weather, &st.cfg.weather.town) {
                let temp = if st.cfg.weather.units == Units::Fahrenheit { format!("{:.0}°F", w.temp * 1.8 + 32.) } else { format!("{:.0}°C", w.temp) };
                let tw = p.measure(&temp, 23., 450);
                let width = (p.measure(&t.name, 23., 450) + tw + 44.).min(464.);
                let x = (470. - width) / 2.;
                text(&t.name, x, 31., width - tw - 40., 23., ink);
                p.circle(x + width - tw - 21., 31., 2.5, col);
                text(&temp, x + width - tw - 2., 31., tw + 4., 23., ink);
            } else {
                center("Set a weather location", 0., 31., 470., 22., dim)
            }
        }
        W::Player => {
            let color = st.cover.as_ref().and_then(|c| c.2).filter(|_| v.accent == 0 && cfg.album_colour && cfg.ember_artwork && st.track.is_some()).unwrap_or(col);
            player::paint(p, st, color, tint)
        }
        W::Calendar => {
            glass(p, x, y, 478., 436., tint);
            label(p, month, x + 36., y + 51., 290., 29., 600, ink, Align::Left);
            label(p, &day.y.to_string(), x + 330., y + 51., 108., 18., 550, col, Align::Right);
            let start = if st.cfg.general.week_starts_monday { 0 } else { 6 };
            for j in 0..7 {
                center(&WEEK[(j + start) % 7][..1], x + 35. + j as f32 * 58., y + 115., 58., 16., dim)
            }
            let offset = (Date::new(day.y, day.m, 1).weekday() + 7 - start) % 7;
            for d in 1..=day.month_len() {
                let i = offset + d as usize - 1;
                let x = x + 35. + (i % 7) as f32 * 58.;
                let yy = y + 161. + (i / 7) as f32 * 46.;
                if day.d == d {
                    p.circle(x + 29., yy, 20., col)
                }
                center(&d.to_string(), x, yy, 58., 19., if d == day.d { rgb(0x121215) } else { ink });
            }
        }
        W::Usage => {
            glass(p, a, y, 478., 205., tint);
            let now = util::now();
            let plan = st.accounts.iter().find(|v| v.id == "codex" && st.cfg.ai.accounts.get(&v.id) != Some(&smooth_core::config::Seat::Hidden));
            let limit = plan.and_then(|v| v.windows.iter().find(|w| w.length == 604800 && (w.resets_at == 0 || w.resets_at > now)));
            p.icon(crate::ui::g::BOLT, rect(a + 31., y + 21., 24., 26.), 22., col);
            label(p, "Codex", a + 65., y + 34., 225., 23., 600, ink, Align::Left);
            label(p, "Weekly limit", a + 278., y + 34., 166., 16., 400, dim, Align::Right);
            if let Some(w) = limit {
                text(&format!("{:.0}% used", w.used), a + 32., y + 81., 252., 32., ink);
                let seen = plan.map_or(0, |v| v.seen);
                let age = (now - seen).max(0);
                let fresh = if seen == 0 {
                    String::new()
                } else if age < 60 {
                    "Just now".to_owned()
                } else if age < 3600 {
                    format!("{}m ago", age / 60)
                } else if age < 86400 {
                    format!("{}h {}m ago", age / 3600, age / 60 % 60)
                } else {
                    format!("{}d ago", age / 86400)
                };
                label(p, &fresh, a + 280., y + 82., 164., 15., 450, if age > 3600 { col } else { dim }, Align::Right);
                p.fill(rect(a + 32., y + 112., 414., 6.), 3., Color::WHITE.alpha(0.14));
                p.fill(rect(a + 32., y + 112., 414. * (w.used / 100.).clamp(0., 1.), 6.), 3., col);
                let left = w.resets_at - now;
                let reset = if left >= 86400 {
                    format!("Resets in {}d {}h", left / 86400, left / 3600 % 24)
                } else if left > 0 {
                    format!("Resets in {}h {}m", left / 3600, left / 60 % 60)
                } else {
                    "Reset time unavailable".to_owned()
                };
                text(&reset, a + 32., y + 141., 410., 15., dim);
            } else {
                let status = if !st.cfg.ai.codex { "Local readings are turned off" } else { "Waiting for a weekly reading" };
                text(status, a + 32., y + 99., 408., 20., dim);
            }
            text(&crate::providers::summary(st), a + 32., y + 174., 414., 15., ink);
        }
        W::Github => {
            glass(p, a, y, 478., 205., tint);
            p.icon(crate::ui::g::CODE, rect(a + 31., y + 21., 24., 26.), 22., col);
            label(p, "GitHub", a + 65., y + 34., 200., 23., 600, ink, Align::Left);
            if st.cfg.feeds.github.is_empty() {
                text("Connect a GitHub account", a + 32., y + 95., 414., 23., ink);
                text("Settings → Weather and accounts", a + 32., y + 135., 414., 16., dim);
                return;
            }
            label(p, "Last 14 days", a + 271., y + 34., 173., 16., 400, dim, Align::Right);
            let metric = st.cfg.feeds.github_metric;
            let values: [_; 14] = std::array::from_fn(|i| st.github.value(day.add(i as i64 - 13), metric));
            let quantity = views::widgets::github_quantity(values[13], metric);
            label(p, &format!("{quantity} today"), a + 32., y + 76., 414., 25., 550, ink, Align::Left);
            text(&st.github.status(), a + 32., y + 176., 414., 15., dim);

            // Negative net changes extend below the same zero line. A hollow
            // mark means there is no reading, a solid dash means zero.
            let high = values.iter().flatten().copied().max().unwrap_or(0).max(0) as f32;
            let low = values.iter().flatten().copied().min().unwrap_or(0).min(0) as f32;
            let scale = 42. / (high - low).max(1.);
            let zero = y + 148. + low * scale;
            for (i, v) in values.into_iter().enumerate() {
                let x = a + 32. + i as f32 * 30.;
                match v {
                    None => p.stroke(rect(x, zero - 1.5, 24., 3.), 1.5, 1., dim.alpha(0.22)),
                    Some(0) => p.fill(rect(x, zero - 2., 24., 4.), 2., dim.alpha(0.35)),
                    Some(n) => {
                        let h = ((n as f32).abs() * scale).max(5.);
                        let top = if n > 0 { zero - h } else { zero };
                        let color = if n > 0 { col } else { dim };
                        p.fill(rect(x, top, 24., h), 2.5, if i == 13 { color } else { color.alpha(0.65) });
                    }
                }
            }
        }
        W::Cpu | W::Gpu | W::Ram | W::Disk | W::System => {
            let s = &st.stats;
            let disk = s.disks.iter().find(|d| d.letter.eq_ignore_ascii_case(&'C'));
            if v.kind != W::System {
                let (title, ratio, subtitle) = match v.kind {
                    W::Cpu => ("CPU", Some(s.cpu as f32), "Processor".into()),
                    W::Gpu => ("GPU", gpu.map(|g| g.0 as f32 / 100.), gpu.map_or("Graphics".into(), |g| format!("{}°C", g.1))),
                    W::Ram => ("Memory", (s.mem_total > 0).then(|| s.mem_used as f32 / s.mem_total as f32), format!("{:.1} GB in use", s.mem_used as f64 / 1073741824.)),
                    _ => ("Disk C", disk.filter(|d| d.total > 0).map(|d| 1. - d.free as f32 / d.total as f32), disk.map_or("Storage".into(), |d| format!("{} GB free", d.free >> 30))),
                };
                glass(p, 0., 0., 264., 116., tint);
                p.ring(60., 58., 35., 5., ratio.unwrap_or_default(), col, ink.alpha(0.12));
                center(&ratio.map_or("—".into(), |n| format!("{:.0}%", n * 100.)), 22., 58., 76., 18., ink);
                text(title, 118., 44., 134., 23., ink);
                text(&subtitle, 118., 76., 134., 16., dim);
                return;
            }
            glass(p, 0., y, 984., 110., tint);
            let rate = |n: f64| if n >= 1e6 { format!("{:.1} MB/s", n / 1e6) } else { format!("{:.0} KB/s", n / 1000.) };
            let values = [
                format!("{:.0}%", s.cpu * 100.),
                gpu.map_or("—".into(), |(g, t)| format!("{g}% · {t}°")),
                if s.mem_total > 0 { format!("{:.0}%", s.mem_used as f64 * 100. / s.mem_total as f64) } else { "—".into() },
                s.disks.iter().find(|d| d.letter.eq_ignore_ascii_case(&'C')).map_or("—".into(), |d| format!("{} GB", d.free >> 30)),
                rate(s.down),
                rate(s.up),
            ];
            for (i, title) in ["CPU", "GPU", "RAM", "C: FREE", "↓ DOWN", "↑ UP"].iter().enumerate() {
                let x = 164. * i as f32;
                if i > 0 {
                    p.fill(rect(x, y + 27., 1., 55.), 0., ink.alpha(0.13))
                }
                center(title, x, y + 36., 164., 14., dim);
                center(&values[i], x, y + 71., 164., 21., if i == 1 { col } else { ink })
            }
        }
    }
}
// The control points are shared with the original Ember ribbon artwork.
fn path(side: Role, phase: f32) -> (f32, f32) {
    let t = phase.rem_euclid(1.) * 3.;
    let lane = t.floor() as usize;
    let mut u = t.fract();
    if lane == 1 {
        u = 1. - u
    }
    let (y0, angle): (f32, f32) = [(712., -0.036), (555., -0.043), (805., 0.039)][lane];
    let (u, xs, ys) = if u < 0.78 { (u / 0.78, [-200., 410., 840., 1360.], [70., -440., 590., -220.]) } else { ((u - 0.78) / 0.22, [1360., 1640., 1690., 2000.], [-220., -640., -580., -480.]) };
    let curve = |[a, b, c, d]: [f32; 4]| {
        let v = 1. - u;
        v * v * v * a + 3. * v * v * u * b + 3. * v * u * u * c + u * u * u * d
    };
    let (x, y) = (curve(xs), curve(ys));
    let (sn, cs) = angle.sin_cos();
    let (x, y) = (x * cs - y * sn, y0 + x * sn + y * cs);
    (if side == Role::Left { 1600. - x } else { x }, y)
}
fn composite(p: &mut Painter, st: &State, v: Placement, area: smooth_core::Rect) -> smooth_core::Rect {
    let (r, k) = widgets::bounds(v, area.w, area.h);
    let r = r.offset(area.x, area.y);
    p.scaled(r, k, |p| paint_widget(p, st, v, st.gpu));
    r
}
fn vector(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0. }
}

pub fn preview(gfx: &Rc<Gfx>, st: &State, name: &str, out: &str, scale: f32, frames: usize) -> Result<()> {
    let side = match name {
        "left" => Role::Left,
        "tv" => Role::Tv,
        _ => Role::Main,
    };
    let (w, h) = (1920., 1080.);
    let (pw, ph) = ((w * scale) as u32, (h * scale) as u32);
    let wall = paper(side, pw)?;
    let mut ctx = Ctx { apps: 10, monitor: 1, w, h };
    let items = side.items(&st.cfg);
    let masks: Vec<_> = if side == Role::Tv || !st.cfg.look.ember_ripple { vec![] } else { (0..3).map(|i| Mask::new(side, i, pw as usize, ph as usize, st.cfg.look.ember_mist)).collect() };
    for frame in 0..frames {
        let lights: Vec<_> = masks.iter().map(|m| (m.bounds(scale), m.frame(accent(st), st.cfg.look.ember_speed, frame as f32 / 30.))).collect();
        let bgra = gfx.offscreen(pw, ph, scale, |p| {
            p.image(&wall, p.area(), 0., 1.);
            for (r, light) in &lights {
                p.image(light, *r, 0., 1.);
            }
            for &v in &items {
                if widgets::shown(st, v) {
                    composite(p, st, v, p.area());
                }
            }
            if side != Role::Tv {
                for (id, r) in layout::islands(st, &gfx.shared, &mut ctx, None) {
                    let what = What::Island(id);
                    render::glass(p, st, r, views::radius(&what, r.h));
                    render::view(p, st, ctx, &what, r);
                }
            }
        })?;
        let file = if frames == 1 { Path::new(out).to_owned() } else { Path::new(out).join(format!("{frame:04}.png")) };
        image::save_png(&file, &image::Pixels { w: pw, h: ph, bgra })?;
    }
    Ok(())
}

mod host;
use host::{host, Shell, Window};

mod reflection;
use reflection::{Beam, Mask};

struct Card {
    item: Placement,
    layer: Layer,
    key: String,
    shown: bool,
}
pub struct Desktop {
    _target: DesktopWindowTarget,
    _base: Layer,
    beams: Vec<Beam>,
    root: ContainerVisual,
    cards: Vec<Card>,
    hwnd: Window,
    m: Monitor,
    side: Role,
    visible: bool,
    key: String,
    painted: bool,
    generation: u64,
}
impl Desktop {
    fn new(gfx: &Rc<Gfx>, st: &State, m: &Monitor, key: String, shell: Shell) -> Result<Self> {
        let window = if st.cfg.look.ember_compatibility { Window::create(m, shell, None, true)? } else { host(m, shell, true)? };
        let embedded = matches!(window.mode(), "raised" | "classic");
        match Self::attach(gfx, st, m, key.clone(), window) {
            Err(err) if embedded => {
                let _ = std::fs::write(util::data_dir().join("ember-fallback.txt"), err.to_string());
                Self::attach(gfx, st, m, key, Window::create(m, shell, None, true)?)
            }
            result => result,
        }
    }
    fn attach(gfx: &Rc<Gfx>, st: &State, m: &Monitor, key: String, hwnd: Window) -> Result<Self> {
        let side = role(m.primary, m.x);
        let c = &gfx.compositor;
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd.0, false)? };
        let root = c.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        let (w, h) = (m.w as f32, m.h as f32);
        let base = gfx.layer()?;
        if !st.cfg.look.ember_overlay {
            let bg = paper(side, m.w.min(3840) as u32)?;
            base.paint(w, h, 1., |p| p.image(&bg, p.area(), 0., 1.))?;
            root.Children()?.InsertAtTop(&base.visual)?;
        }
        let mut beams = vec![];
        if side != Role::Tv {
            if st.cfg.look.ember_ripple && st.look.animations {
                for i in 0..3 {
                    let b = Beam::new(gfx, st, m, side, i)?;
                    b.layer.visual.SetIsVisible(false)?;
                    root.Children()?.InsertAtTop(&b.layer.visual)?;
                    beams.push(b);
                }
            }
        }
        Ok(Self { _target: target, _base: base, beams, root, cards: vec![], hwnd, m: m.clone(), side, visible: false, key, painted: false, generation: gfx.generation() })
    }
    pub fn usage_visible(&self) -> bool {
        self.visible && self.cards.iter().any(|v| v.item.kind == W::Usage)
    }
    pub fn wants_stats(&self) -> bool {
        self.visible && self.cards.iter().any(|v| widgets::stats(v.item.kind))
    }
    pub fn needs(&self, kind: W) -> bool {
        self.visible && self.cards.iter().any(|v| v.item.kind == kind || v.item.kind == W::System)
    }

    fn update(&mut self, gfx: &Rc<Gfx>, st: &State, on: bool, gpu: Option<(u32, u32)>) -> Result<()> {
        if self.visible != on {
            for b in &self.beams {
                b.run(on)?
            }
            self.visible = on;
        }
        if !on && self.painted {
            return Ok(());
        }
        let items = self.side.items(&st.cfg);
        let (w, h) = (self.m.w as f32, self.m.h as f32);
        // Keep the host, wallpaper and animation alive across layout edits.
        while self.cards.len() > items.len() {
            let card = self.cards.pop().unwrap();
            self.root.Children()?.Remove(&card.layer.visual)?;
        }
        for (i, v) in items.into_iter().enumerate() {
            if self.cards.len() == i {
                let layer = gfx.layer()?;
                layer.visual.SetIsVisible(false)?;
                self.root.Children()?.InsertAtTop(&layer.visual)?;
                self.cards.push(Card { item: v, layer, key: String::new(), shown: false });
            }
            let card = &mut self.cards[i];
            let show = widgets::shown(st, v);
            let (r, k) = widgets::bounds(v, w, h);
            if card.item != v || card.key.is_empty() {
                card.layer.visual.SetOffset(vector(r.x.round(), r.y.round()))?;
                if (Placement { x: v.x, y: v.y, ..card.item }) != v {
                    card.key.clear()
                }
                card.item = v;
            }
            if show {
                let key = widgets::key(st, v, gpu);
                if card.key != key {
                    let (a, b) = widgets::size(v);
                    card.layer.paint(a, b, k, |p| paint_widget(p, st, v, gpu))?;
                    card.key = key;
                }
            }
            if show != card.shown {
                card.layer.visual.SetIsVisible(show)?;
                card.shown = show;
            }
        }
        self.painted = true;
        Ok(())
    }
}

pub fn sync(layers: &mut Vec<Desktop>, gfx: &Rc<Gfx>, st: &State, covered: &[isize], game: bool) -> String {
    if !st.cfg.look.ember_desktop {
        layers.clear();
        return String::new();
    }
    let key = format!("{:?}{:?}{:?}{:?}{:?}", st.cfg.look, st.cfg.general.clock, st.cfg.weather, st.look.animations, accent(st));
    let monitors = util::monitors();
    let expected = monitors.len();
    let shell = Shell::inspect(layers.is_empty(), !st.cfg.look.ember_compatibility);
    let before = layers.len();
    layers.retain(|d| {
        d.key == key
            && d.generation == gfx.generation()
            && monitors.iter().any(|m| (m.id, m.x, m.y, m.w, m.h, m.primary) == (d.m.id, d.m.x, d.m.y, d.m.w, d.m.h, d.m.primary))
            && d.hwnd.maintain(shell)
    });
    let changed = before != layers.len() || layers.len() != monitors.len();
    for m in monitors {
        let on = !game
            && !covered.contains(&m.id)
            && !st.wins.iter().any(|w| {
                if w.monitor != m.id || w.minimized {
                    return false;
                }
                unsafe {
                    let h = util::hwnd(w.hwnd);
                    let mut r = RECT::default();
                    IsZoomed(h).as_bool() || GetWindowRect(h, &mut r).is_ok() && r.left <= m.x + 4 && r.right >= m.x + m.w - 4 && r.top <= m.y + 4 && r.bottom >= m.y + m.h - 4
                }
            });
        if !layers.iter().any(|d| d.m.id == m.id) {
            match Desktop::new(gfx, st, &m, key.clone(), shell) {
                Ok(d) => layers.push(d),
                Err(e) => {
                    let _ = std::fs::write(util::data_dir().join("ember-error.txt"), e.to_string());
                    continue;
                }
            }
        }
        if let Some(d) = layers.iter_mut().find(|d| d.m.id == m.id) {
            if let Err(e) = d.update(gfx, st, on, st.gpu) {
                let _ = std::fs::write(util::data_dir().join("ember-error.txt"), e.to_string());
            }
        }
    }
    if changed {
        let mut report = format!("{shell:?}\n");
        for d in layers.iter() {
            report += &format!("{} {}x{} @ {},{} {} visible={} active={}\n", d.m.name, d.m.w, d.m.h, d.m.x, d.m.y, d.hwnd.mode(), unsafe { IsWindowVisible(d.hwnd.0).as_bool() }, d.visible);
        }
        let _ = std::fs::write(util::data_dir().join("ember-host.txt"), report);
    }
    let mode = if layers.len() < expected {
        "Check ember-error.txt"
    } else if layers.iter().any(|d| d.hwnd.mode() == "bottom") {
        "Bottom layer"
    } else if layers.iter().any(|d| d.hwnd.mode() == "popup") {
        "Window layer"
    } else {
        "Behind icons"
    };
    format!("{} of {expected} displays   ·   {mode}", layers.len())
}

// Off-screen validation. Never registers a taskbar, changes wall settings or captures input.
pub fn check(gfx: &Rc<Gfx>, st: &mut State, out: &str, scale: f32, demo: bool) -> Result<()> {
    win::register()?;
    if !demo {
        let mut sample = smooth_platform::stats::Sampler::default();
        sample.sample(true, false);
        st.now = util::local_now();
        st.day = st.today();
        st.accounts = crate::jobs::codex_home().and_then(|p| crate::jobs::codex(p.join("sessions"), crate::jobs::age(&p.join("auth.json")))).into_iter().collect();
        st.accounts.extend(crate::allowances::plans(true, true));
        st.github = Default::default();
        st.track = None;
        st.weather = None;
        st.gpu = crate::gpu::Gpu::open().and_then(|g| g.sample());
        std::thread::sleep(std::time::Duration::from_millis(400));
        st.stats = sample.sample(true, false);
    }
    let mut report = format!("Codex: {} • {} • GPU: {:?}, CPU: {:.1}%\n", st.accounts.iter().any(|p| p.id == "codex"), crate::providers::summary(st), st.gpu, st.stats.cpu * 100.);
    for (i, (x, w, h)) in [(0, 1920, 1080), (-1920, 1920, 1080), (1920, 3840, 2160)].into_iter().enumerate() {
        let m = Monitor { id: i as isize, name: format!("preview {i}"), x, y: 0, w, h, scale: 1., primary: i == 0 };
        let handle = unsafe {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                win::CLASS,
                w!("Ember test"),
                WS_POPUP,
                0,
                0,
                w,
                h,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?
        };
        if i == 0 {
            let shell = Shell::inspect(false, false);
            report += &format!("{shell:?}\n");
            let test = host(&m, shell, false).and_then(|hidden| {
                assert!(!unsafe { IsWindowVisible(hidden.0).as_bool() });
                report += &format!("Hidden mode: {}\n", hidden.mode());
                Desktop::attach(gfx, st, &m, String::new(), hidden)
            });
            report += &format!("Hidden desktop surface: {:?}\n", test.as_ref().map(|_| ()));
            let _ = std::fs::write(util::data_dir().join("ember-check.txt"), &report);
            drop(test?);
            // Verify the layered child path too, under a test window we own.
            let child = Window::child_probe(&m, handle)?;
            let mut surface = Desktop::attach(gfx, st, &m, String::new(), child)?;
            surface.update(gfx, st, false, st.gpu)?;
            assert!(surface.painted);
            report += "Hidden layered child: first paint while covered OK\n";
            drop(surface);
            report += &format!("Hidden frame: {}\n", crate::explorer::probe(handle));
        }
        let mut d = Desktop::attach(gfx, st, &m, String::new(), Window::test(handle))?;
        d.update(gfx, st, true, st.gpu)?;
        d.update(gfx, st, false, st.gpu)?;
        assert!(!d.wants_stats() && !d.usage_visible());
        d.update(gfx, st, true, st.gpu)?;
        if demo {
            let saved = st.cfg.desktop.clone();
            let mode = st.cfg.look.ember_music;
            st.cfg.look.ember_music = 2;
            *d.side.slot(&mut st.cfg.desktop) =
                Some(vec![Placement { kind: W::Player, scale: 150, ..Placement::default() }, Placement { kind: W::Usage, ..Placement::default() }, Placement { kind: W::Gpu, ..Placement::default() }]);
            d.update(gfx, st, true, st.gpu)?;
            assert!(d.usage_visible() && d.wants_stats() && d.needs(W::Gpu) && !d.needs(W::Disk));
            let layer = &d.cards[0].layer.visual;
            assert_eq!(layer.Size()?.X, 780. * w as f32 / 1920.);
            let x = layer.Offset()?.X;
            let old = layer.clone();
            d.side.slot(&mut st.cfg.desktop).as_mut().unwrap()[0].x += 20;
            d.update(gfx, st, true, st.gpu)?;
            assert!(old == d.cards[0].layer.visual);
            assert_eq!(old.Offset()?.X - x, 20. * w as f32 / 1920.);
            st.cfg.look.ember_music = 3;
            d.update(gfx, st, true, st.gpu)?;
            assert!(!old.IsVisible()?);
            *d.side.slot(&mut st.cfg.desktop) = Some(vec![]);
            d.update(gfx, st, false, st.gpu)?;
            assert_eq!(d.cards.len(), 3);
            d.update(gfx, st, true, st.gpu)?;
            assert!(d.cards.is_empty() && !d.wants_stats());
            st.cfg.desktop = saved;
            st.cfg.look.ember_music = mode;
            d.update(gfx, st, true, st.gpu)?;
            report += "Layout: native resize, reposition, hide, suspend and remove OK\n";
        }
        report += &format!("{:?}: {w}x{h} · {} light layers · {} synchronized · pause/resume OK\n", d.side, d.beams.len(), d.beams.iter().filter(|b| b.synchronized()).count());
    }
    let _ = std::fs::write(util::data_dir().join("ember-check.txt"), report);
    preview(gfx, st, "left", out, scale, 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playback_modes() {
        for (mode, expected) in [[false, false, true], [false, true, true], [true, true, true], [false, false, false]].into_iter().enumerate() {
            assert_eq!([None, Some(false), Some(true)].map(|x| media(mode as u8, x)), expected);
        }
    }
    #[test]
    fn monitor_roles() {
        assert_eq!(role(true, 0), Role::Main);
        assert_eq!(role(false, -1920), Role::Left);
        assert_eq!(role(false, 1920), Role::Tv)
    }
    #[test]
    fn mirrored_beams() {
        for n in 0..600 {
            let f = n as f32 / 600.;
            let (a, b) = path(Role::Left, f);
            let (x, y) = path(Role::Main, f);
            assert!((a + x - 1600.).abs() < 0.001 && (b - y).abs() < 0.001)
        }
    }
}
