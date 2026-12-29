//! Local quota records and an optional dashboard login, kept separate from the Codex poll.
use crate::state::State;
use crate::{
    app::{App, Tick},
    jobs::Msg,
    views::topic,
};
use smooth_core::{
    config::{Ai, Seat},
    usage::{self, Plan},
};
use smooth_platform::util;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub enum Action {
    Connect,
    Refresh,
    Stop,
}

#[derive(Default)]
pub struct Dashboard {
    pub busy: bool,
    pub failed: bool,
    readings: Vec<Plan>,
    next: Option<Instant>,
    note: String,
}

impl Dashboard {
    pub fn status(&self) -> &str {
        if self.note.is_empty() {
            "Optional sign-in for current plan percentages"
        } else {
            &self.note
        }
    }
    pub fn due(&self, cfg: &Ai) -> bool {
        cfg.cursor_link && (cfg.cursor || cfg.grok_bot) && !self.busy && self.next.is_none_or(|t| Instant::now() >= t)
    }
    pub fn combine(&self, mut local: Vec<Plan>, cfg: &Ai, now: i64) -> Vec<Plan> {
        if cfg.cursor_link {
            // Do not import an expired window as 0% used in the next cycle.
            for p in &self.readings {
                if now - p.seen > 3600 {
                    continue;
                }
                let mut plan = p.clone();
                plan.windows.retain(|w| w.resets_at == 0 || w.resets_at > now);
                if !plan.windows.is_empty() {
                    local.push(plan);
                }
            }
        }
        let unified = local.iter().any(|p| p.id == "cursor-grok");
        local.retain(|p| match p.id.as_str() {
            "cursor" => cfg.cursor && !unified,
            "grokbot" => cfg.grok_bot && !unified,
            "cursor-grok" => cfg.cursor || cfg.grok_bot,
            _ => true,
        });
        usage::merge(local)
    }
}

impl App {
    pub fn cursor_dashboard(&mut self, action: Action) {
        if self.st.dashboard.busy {
            return;
        }
        if matches!(action, Action::Stop) {
            self.st.dashboard = Dashboard::default();
            self.set(|c| c.ai.cursor_link = false);
            self.st.accounts.retain(|p| !matches!(p.id.as_str(), "cursor" | "cursor-grok" | "grokbot"));
            self.dirty |= topic::VIEW | topic::LIMITS;
            return;
        }
        let interactive = matches!(action, Action::Connect);
        if !interactive && !self.st.cfg.ai.cursor_link {
            return;
        }
        self.st.dashboard.busy = true;
        self.dirty |= topic::VIEW;
        let link = self.link.clone();
        let worker = crate::connection::spawn(move || {
            let result = std::panic::catch_unwind(|| crate::connection::run(interactive)).unwrap_or_else(|_| Err("Cannot start the usage window".into())).and_then(|(cursor, grok)| {
                let plans = crate::allowances::dashboard(&cursor, &grok, util::now());
                if plans.is_empty() {
                    Err("No current allowances reported".into())
                } else {
                    Ok(plans)
                }
            });
            link.send(Msg::Cursor(interactive, result));
        });
        if worker.is_err() {
            self.cursor_result(interactive, Err("Unable to start the Cursor window thread".into()));
        }
    }
    pub fn cursor_result(&mut self, interactive: bool, result: Result<Vec<Plan>, String>) {
        let d = &mut self.st.dashboard;
        d.busy = false;
        d.failed = result.is_err();
        d.next = Some(Instant::now() + Duration::from_secs(if d.failed { 900 } else { 300 }));
        match result {
            Ok(plans) => {
                // The Grok endpoint may still work after the Cursor session
                // expires. Keep the retry button available in that case.
                d.failed = self.st.cfg.ai.cursor && !plans.iter().any(|p| matches!(p.id.as_str(), "cursor" | "cursor-grok"));
                d.note = if plans.iter().any(|p| p.id == "cursor-grok") {
                    "Connected to the shared weekly plan"
                } else if plans.iter().any(|p| p.id == "cursor") {
                    "Connected to Cursor"
                } else {
                    "Connected to Grok Bot only"
                }
                .into();
                d.readings = plans;
                if interactive {
                    self.set(|c| c.ai.cursor_link = true);
                }
                self.after(Tick::Limits, 0);
            }
            Err(err) => {
                d.note = err;
                if interactive {
                    d.readings.clear();
                }
            }
        }
        self.dirty |= topic::VIEW | topic::LIMITS;
    }
}

const PROVIDERS: [(&str, &str, &[&str]); 2] = [("Cursor", "cursor", &["Cursor", "Anysphere.Cursor"]), ("Grok Bot", "grok", &["Grok Bot", "GrokBot", "electron.app.Grok Bot", "electron.app.GrokBot"])];

fn matches_app(id: &str, aliases: &[&str]) -> bool {
    let file = id.rsplit(['\\', '/']).next().unwrap_or(id);
    let name = match file.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("exe") => stem,
        _ => file,
    };
    aliases.iter().any(|alias| name.eq_ignore_ascii_case(alias))
}

fn elapsed(seconds: i64) -> String {
    match seconds {
        ..=0 => "0m".into(),
        1..60 => "<1m".into(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86400 => format!("{}h {:02}m", seconds / 3600, seconds / 60 % 60),
        _ => format!("{}d", seconds / 86400),
    }
}

fn readings(st: &State, now: i64, compact: bool) -> [(String, String); 2] {
    let today = st.screen.days.get(&st.today().key());
    PROVIDERS.map(|(name, key, aliases)| {
        let ai = &st.cfg.ai;
        let quota = st
            .accounts
            .iter()
            .filter(|p| ai.accounts.get(&p.id) != Some(&Seat::Hidden) && p.name.to_ascii_lowercase().contains(key))
            .filter_map(|p| {
                // An expired reading doesn't prove the new period is untouched.
                let mut plan = p.clone();
                plan.windows.retain(|w| w.resets_at == 0 || w.resets_at > now);
                Some((p.seen, plan.main(ai.number, now)?.used))
            })
            .max_by_key(|(seen, _)| *seen);
        let detail = if let Some((seen, used)) = quota {
            let value = if key == "grok" && used > 0.0 && used < 1.0 { 1.0 } else { used };
            let mut text = format!("{value:.0}% used");
            if !compact && seen > 0 {
                let age = now.saturating_sub(seen);
                if age < 60 {
                    text = format!("{text} · just now");
                } else {
                    text.push_str(&format!(" · {} ago", elapsed(age)));
                }
            }
            text
        } else if !ai.activity_fallback {
            if compact {
                String::new()
            } else if key == "cursor" && !ai.cursor_link {
                "Connect in AI limits".to_owned()
            } else if key == "grok" {
                "Waiting for weekly usage".to_owned()
            } else {
                "No current reading".to_owned()
            }
        } else {
            let seconds = today
                .into_iter()
                .flatten()
                .filter(|(id, _)| matches_app(id, aliases) || st.app(id).is_some_and(|app| matches_app(&app.name, aliases) || matches_app(&app.target, aliases)))
                .map(|(_, seconds)| *seconds)
                .sum();
            let label = if compact { "active today" } else { "foreground today" };
            format!("{} {label}", elapsed(seconds))
        };
        (name.into(), detail)
    })
}

fn enabled(st: &State) -> [bool; 2] {
    let ai = &st.cfg.ai;
    let visible = |id: &str| ai.accounts.get(id) != Some(&Seat::Hidden);
    let shared = st.accounts.iter().any(|p| p.id == "cursor-grok");
    if shared {
        return [(ai.cursor || ai.grok_bot) && visible("cursor-grok"), false];
    }
    [ai.cursor && visible("cursor"), ai.grok_bot && visible("grokbot")]
}
pub fn displayed_usage(p: &Plan, used: f32) -> f32 {
    if matches!(p.id.as_str(), "grokbot" | "cursor-grok") && used > 0. && used < 1. {
        1.
    } else {
        used
    }
}

// These summaries always state the used percentage, even when the dock
// is configured to show what remains. Only the two native buckets are split.
fn visible(st: &State, compact: bool) -> Vec<(String, String)> {
    let now = util::now();
    let shared = st.accounts.iter().any(|p| p.id == "cursor-grok");
    let mut rows = Vec::with_capacity(3);
    for (index, ((name, detail), on)) in readings(st, now, compact).into_iter().zip(enabled(st)).enumerate() {
        if !on {
            continue;
        }
        let id = if shared {
            "cursor-grok"
        } else if index == 0 {
            "cursor"
        } else {
            "grokbot"
        };
        let name = if shared { "Shared week".to_owned() } else { name };
        let Some(plan) = st.accounts.iter().find(|p| p.id == id) else {
            rows.push((name, detail));
            continue;
        };
        let current = |w: &&usage::Window| w.resets_at == 0 || w.resets_at > now;
        let mut windows: Vec<_> = plan.windows.iter().filter(current).filter(|w| !w.label.is_empty()).collect();
        if windows.is_empty() {
            windows.extend(plan.windows.iter().filter(current));
        }
        if windows.is_empty() {
            rows.push((name, detail));
            continue;
        }
        for w in windows {
            let label = match (id, w.label.as_str(), compact) {
                ("cursor", "Cursor Models", true) => "Cursor",
                ("cursor", "Other Models", true) => "Other",
                ("cursor", s, _) if !s.is_empty() => s,
                ("grokbot", "Trial", _) => "Grok Bot trial",
                ("grokbot", _, false) => "Grok Bot weekly",
                _ => &name,
            };
            let value = displayed_usage(plan, w.used);
            let mut text = format!("{value:.0}% used");
            if !compact && w.resets_at > now {
                let date = smooth_core::date::Date::of(util::to_local(w.resets_at));
                let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][date.m as usize - 1];
                text.push_str(&format!("   ·   resets {month} {}", date.d));
            }
            rows.push((label.to_owned(), text));
        }
    }
    rows
}
pub fn count(st: &State) -> usize {
    visible(st, false).len()
}
pub fn rows(st: &State) -> impl Iterator<Item = (String, String)> {
    visible(st, false).into_iter()
}
pub fn summary(st: &State) -> String {
    visible(st, true).into_iter().filter(|(_, detail)| !detail.is_empty()).map(|(name, detail)| format!("{name} {detail}")).collect::<Vec<_>>().join("   ·   ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::{config::Config, usage};

    fn state() -> State {
        let mut cfg = Config::default();
        cfg.ai.activity_fallback = true;
        State::new(cfg, util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None })
    }

    #[test]
    fn dashboard_is_opt_in_and_never_double_counts_a_shared_week() {
        let mut st = state();
        assert!(!st.dashboard.due(&st.cfg.ai));
        st.cfg.ai.cursor_link = true;
        assert!(st.dashboard.due(&st.cfg.ai));
        let now = util::now();
        let raw = serde_json::json!({"isUnified":true,"usagePercent":23,"nextResetTimestampUtc":now+200});
        st.dashboard.readings = crate::allowances::dashboard(&serde_json::Value::Null, &raw, now);
        let mut other = st.dashboard.readings[0].clone();
        other.id = "grokbot".into();
        st.accounts = st.dashboard.combine(vec![other], &st.cfg.ai, now);
        assert_eq!(st.accounts.len(), 1);
        assert_eq!(count(&st), 1);
        assert_eq!(summary(&st), "Shared week 23% used");
        assert!(st.dashboard.combine(vec![], &st.cfg.ai, now + 210).is_empty());
    }

    #[test]
    fn split_cursor_keeps_both_zeroes_and_a_shared_reset_date() {
        let mut st = state();
        let now = util::now();
        let c = serde_json::json!({"individualUsage":{"plan":{"totalPercentUsed":0,"autoPercentUsed":0,"apiPercentUsed":0}},"billingCycleEnd":now+26*86400});
        let g = serde_json::json!({"usagePercent":0.248,"nextResetTimestampUtc":now+86400});
        st.accounts = crate::allowances::dashboard(&c, &g, now);
        assert_eq!(count(&st), 3);
        let r = visible(&st, false);
        assert_eq!(r[0].0, "Cursor Models");
        assert_eq!(r[1].0, "Other Models");
        assert_eq!(r[0].1, r[1].1);
        assert!(r[0].1.starts_with("0% used   ·   resets "));
        assert!(r[2].1.starts_with("1% used"));
        st.cfg.ai.cursor = false;
        assert_eq!(summary(&st), "Grok Bot 1% used");
    }

    #[test]
    fn foreground_is_today_only_and_uses_exact_app_names() {
        let mut st = state();
        let day = st.today();
        st.screen.add(day, r"C:\Apps\CURSOR.exe", 63);
        st.screen.add(day, "Anysphere.Cursor", 60);
        st.screen.add(day, "CursorFX.exe", 3600);
        st.screen.add(day, "electron.app.Grok Bot", 20);
        st.screen.add(day.add(-1), "GrokBot.exe", 500);
        let [cursor, grok] = readings(&st, util::now(), false);
        assert_eq!(cursor.1, "2m foreground today");
        assert_eq!(grok.1, "<1m foreground today");
        st.cfg.ai.cursor = false;
        assert_eq!(summary(&st), "Grok Bot <1m active today");
        st.cfg.ai.grok_bot = false;
        assert!(summary(&st).is_empty());
        assert_eq!(count(&st), 0);
    }

    #[test]
    fn imported_limits_override_activity_until_hidden_or_expired() {
        let mut st = state();
        let now = 1_800_000_000;
        st.accounts = usage::own(
            r#"{"accounts":[
            {"name":"Cursor Pro","windows":[{"used":8,"of":20,"resets_at":1800000001}]},
            {"name":"My GROK","windows":[{"used":71}]}
        ]}"#,
            "source",
            now - 180,
        );
        let [cursor, grok] = readings(&st, now, false);
        assert_eq!(cursor.1, "40% used · 3m ago");
        assert_eq!(grok.1, "71% used · 3m ago");
        st.cfg.ai.accounts.insert(st.accounts[1].id.clone(), Seat::Hidden);
        for (_, value) in readings(&st, now + 1, true) {
            assert_eq!(value, "0m active today");
        }
    }
}
