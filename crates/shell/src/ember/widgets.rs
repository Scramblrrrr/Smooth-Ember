use super::*;
use smooth_core::{config::DesktopLayout, Rect};

impl Role {
    pub(super) fn slot(self, layout: &mut DesktopLayout) -> &mut Option<Vec<Placement>> {
        match self {
            Self::Main => &mut layout.main,
            Self::Left => &mut layout.left,
            Self::Tv => &mut layout.tv,
        }
    }
    pub(super) fn items(self, cfg: &Config) -> Vec<Placement> {
        let saved = match self {
            Self::Main => &cfg.desktop.main,
            Self::Left => &cfg.desktop.left,
            Self::Tv => &cfg.desktop.tv,
        };
        if let Some(list) = saved {
            return list.clone();
        }
        let l = &cfg.look;
        let mut items = vec![];
        let scale = match l.ember_size {
            0 => 86,
            2 => 113,
            _ => 100,
        };
        let mut add = |kind, x: i32, y: i32| items.push(Placement { kind, x: 960 + (x - 500) * scale / 100, y: 491 + (y - 300) * scale / 100, scale: scale as u16, ..Placement::default() });
        match self {
            Self::Main => {
                if l.ember_clock {
                    add(W::Clock, 500, 204)
                }
                if l.ember_weather {
                    add(W::Weather, 500, 385)
                }
                if l.ember_music != 3 {
                    add(W::Player, 500, 514)
                }
            }
            Self::Left => {
                let y = if l.ember_system { 14 } else { 85 };
                let pair = l.ember_calendar && (l.ember_usage || l.ember_activity);
                let x = if pair { 753 } else { 500 };
                if l.ember_calendar {
                    add(W::Calendar, if pair { 247 } else { 500 }, y + 218)
                }
                if l.ember_usage {
                    add(W::Usage, x, y + if l.ember_activity { 103 } else { 218 })
                }
                if l.ember_activity {
                    add(W::Github, x, y + if l.ember_usage { 334 } else { 218 })
                }
                if l.ember_system {
                    add(W::System, 500, if l.ember_calendar || l.ember_usage || l.ember_activity { 533 } else { 300 })
                }
            }
            Self::Tv => {}
        }
        items
    }
}
pub(crate) fn has(cfg: &Config, kind: W) -> bool {
    cfg.look.ember_desktop && [Role::Main, Role::Left, Role::Tv].into_iter().any(|r| r.items(cfg).iter().any(|v| v.kind == kind))
}

pub(super) fn size(v: Placement) -> (f32, f32) {
    match v.kind {
        W::Clock if v.style == 2 => (280., if v.date { 328. } else { 280. }),
        W::Clock => (600., if v.date { 264. } else { 212. }),
        W::Date => (520., 68.),
        W::Weather => (470., 62.),
        W::Player => (520., 136.),
        W::Calendar => (478., 436.),
        W::Usage | W::Github => (478., 205.),
        W::System => (984., 110.),
        W::Cpu | W::Gpu | W::Ram | W::Disk => (264., 116.),
    }
}
pub(super) fn bounds(v: Placement, w: f32, h: f32) -> (Rect, f32) {
    let (a, b) = size(v);
    let k = (w / 1920.).min(h / 1080.) * v.scale as f32 / 100.;
    let (rw, rh) = (a * k, b * k);
    let x = (v.x as f32 * w / 1920. - rw / 2.).clamp(0., (w - rw).max(0.));
    let y = (v.y as f32 * h / 1080. - rh / 2.).clamp(0., (h - rh).max(0.));
    (rect(x, y, rw, rh), k)
}
pub(super) fn constrain(mut v: Placement) -> Placement {
    v.repair();
    let (r, _) = bounds(v, 1920., 1080.);
    v.x = r.cx().round() as i32;
    v.y = r.cy().round() as i32;
    v
}

pub(super) fn color(st: &State, index: u8) -> Color {
    match index {
        1 => rgb(0xffcf9b),
        2 => rgb(0xf7f5f1),
        3 => rgb(0x85dcc3),
        4 => rgb(0x82bffa),
        5 => rgb(0xc1a3ff),
        _ => accent(st),
    }
}
pub(super) fn clock(p: &Painter, st: &State, v: Placement, ink: Color, col: Color) {
    let time = st.now + i64::from(v.offset_minutes) * 60;
    let day = Date::of(time);
    let min = time.rem_euclid(86400) / 60;
    let h24 = match v.format {
        1 => true,
        2 => false,
        _ => st.h24(),
    };
    let h = if h24 { min / 60 } else { (min / 60 + 11) % 12 + 1 };
    let (w, ht) = size(v);
    let caption = format!("{}   ·   {} {}", WEEK[day.weekday()].to_uppercase(), MONTHS[day.m as usize - 1].to_uppercase(), day.d);
    if v.kind == W::Date {
        label(p, &caption, 0., ht / 2., w, 24., 550, col, Align::Center);
        return;
    }
    if v.style == 2 {
        let at = |turns: f32, r: f32| {
            let (s, c) = (turns * std::f32::consts::TAU).sin_cos();
            (140. + s * r, 140. - c * r)
        };
        p.circle(140., 140., 136., rgb(0x131418).alpha((st.cfg.look.tint + v.tint as f32 / 100.).clamp(0.1, 0.94)));
        p.arc(140., 140., 136., 1.6, 0., 1., ink.alpha(0.35));
        for n in 0..60 {
            let a = n as f32 / 60.;
            let major = n % 5 == 0;
            p.segment(at(a, if major { 107. } else { 117. }), at(a, 121.), if major { 3.4 } else { 1.6 }, if major { ink } else { ink.alpha(0.40) });
        }
        let hour = (min % 720) as f32 / 720.;
        let minute = (min % 60) as f32 / 60.;
        p.segment(at(hour, -9.), at(hour, 65.), 8., ink);
        p.segment(at(minute, -14.), at(minute, 96.), 4.5, col);
        p.circle(140., 140., 7., col);
        p.circle(140., 140., 3., rgb(0x161619));
        if v.date {
            label(p, &caption, 0., 303., w, 15., 550, ink, Align::Center)
        }
    } else {
        if v.date {
            label(p, &caption, 0., 24., w, 19., 500, ink, Align::Center)
        }
        let y = ht - 104.;
        let weight = if v.style == 1 { 600 } else { 200 };
        let font = if v.style == 1 { 176. } else { 197. };
        label(p, &format!("{h:02}"), 0., y, 270., font, weight, ink, Align::Right);
        let radius = if v.style == 1 { 10. } else { 5. };
        for d in [-34., 34.] {
            p.circle(300., y + d, radius, col)
        }
        label(p, &format!("{:02}", min % 60), 330., y, 270., font, weight, ink, Align::Left);
        if !h24 {
            label(p, if min < 720 { "AM" } else { "PM" }, 545., y + 49., 53., 17., 550, col, Align::Left)
        }
    }
}
pub(super) fn shown(st: &State, v: Placement) -> bool {
    match v.kind {
        W::Player => media(st.cfg.look.ember_music, st.track.as_ref().map(|t| t.playing)),
        W::Weather => st.weather.is_some() && st.cfg.weather.town.is_some(),
        _ => true,
    }
}

pub(super) fn stats(kind: W) -> bool {
    matches!(kind, W::System | W::Cpu | W::Gpu | W::Ram | W::Disk)
}

pub(super) fn key(st: &State, v: Placement, gpu: Option<(u32, u32)>) -> String {
    match v.kind {
        W::Player => format!("{:?}{:?}", st.track.as_ref().map(|t| (&t.title, &t.artist, t.playing, t.duration.round() as i64)), st.cover.as_ref().map(|c| Rc::as_ptr(&c.1))),
        W::Weather => format!("{:?}", st.weather.as_ref().map(|w| w.temp)),
        W::Clock => format!("{}{}", st.now / 60, st.h24()),
        W::Calendar | W::Date => format!("{:?}{}", st.today(), st.cfg.general.week_starts_monday),
        W::Usage => format!("{}{:?}{:?}{}", st.now / 60, st.cfg.ai, st.accounts, crate::providers::summary(st)),
        W::Github => format!("{:?}:{:?}:{}:{}:{}", st.today(), st.cfg.feeds.github_metric, st.github.revision, st.github.busy, st.cfg.feeds.github),
        W::Gpu => format!("{gpu:?}"),
        W::Cpu => format!("{:.0}", st.stats.cpu * 100.),
        W::Ram => format!("{}:{}", st.stats.mem_used >> 20, st.stats.mem_total >> 20),
        W::Disk => format!("{:?}", st.stats.disks),
        W::System => format!("{:?}{gpu:?}", st.stats),
    }
}
