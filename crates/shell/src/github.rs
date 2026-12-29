//! One account, measurement and calendar shared by the bar and Ember.
//! The UI only receives grouped values. Repository names and diffs are never persisted.
mod public;
mod signed;

use crate::jobs::{Link, Msg};
use serde_json::Value;
use smooth_core::config::{Config, DesktopWidget, Feeds, GithubMetric, Island};
use smooth_core::date::Date;
use smooth_platform::util;
use std::collections::{BTreeMap, HashMap, HashSet};

pub fn enabled(cfg: &Config) -> bool {
    cfg.bar.order.contains(&Island::Github) || crate::ember::has(cfg, DesktopWidget::Github)
}

#[derive(Clone, Debug)]
struct Row {
    sha: String,
    utc: i64,
    lines: Option<(u64, u64)>,
}
#[derive(Default, Debug, Clone)]
struct Batch {
    rows: Vec<Row>,
    partial: bool,
}

fn valid_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn valid_repo(s: &str) -> bool {
    s.split_once('/').is_some_and(|(owner, repo)| {
        !owner.is_empty()
            && !matches!(repo, "" | "." | "..")
            && owner.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            && repo.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_'))
    })
}
fn iso(t: i64) -> String {
    let d = t.rem_euclid(86400);
    format!("{}T{:02}:{:02}:{:02}Z", Date::of(t).key(), d / 3600, d / 60 % 60, d % 60)
}
fn parse_time(s: &str) -> Option<i64> {
    if !s.is_ascii() || s.len() < 20 || &s[10..11] != "T" || &s[13..14] != ":" || &s[16..17] != ":" {
        return None;
    }
    let day = Date::parse(&s[..10])?;
    if day.key() != s[..10] {
        return None;
    }
    fn two(s: &str, limit: i64) -> Option<i64> {
        if !s.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        s.parse::<i64>().ok().filter(|v| *v < limit)
    }
    let secs = two(&s[11..13], 24)? * 3600 + two(&s[14..16], 60)? * 60 + two(&s[17..19], 60)?;
    let mut zone = &s[19..];
    if let Some(rest) = zone.strip_prefix('.') {
        let n = rest.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 {
            return None;
        }
        zone = &rest[n..];
    }
    let offset = match zone.as_bytes() {
        b"Z" => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let seconds = two(&zone[1..3], 24)? * 3600 + two(&zone[4..], 60)? * 60;
            if *sign == b'-' {
                -seconds
            } else {
                seconds
            }
        }
        _ => return None,
    };
    Some(day.at(0) + secs - offset)
}

#[derive(Default, Debug)]
struct Counts {
    commits: i64,
    added: i64,
    removed: i64,
    missing: bool,
}
impl Counts {
    fn get(&self, m: GithubMetric) -> Option<i64> {
        use GithubMetric::*;
        Some(match m {
            Commits => self.commits,
            _ if self.missing => return None,
            Added => self.added,
            Removed => self.removed,
            Changed => self.added.saturating_add(self.removed),
            Net => self.added - self.removed,
        })
    }
}
#[derive(Default, Debug)]
struct Report {
    days: BTreeMap<Date, Counts>,
    since: Date,
    through: Date,
    public: bool,
    partial: bool,
    lines: bool,
    refreshed: i64,
}
fn aggregate(batch: Batch, today: Date, public: bool, lines: bool, local: impl Fn(i64) -> i64) -> Report {
    let since = today.add(-167);
    let mut unique: HashMap<String, Row> = HashMap::new();
    for mut row in batch.rows {
        row.sha.make_ascii_lowercase();
        unique
            .entry(std::mem::take(&mut row.sha))
            .and_modify(|prev| {
                if prev.lines.is_none() {
                    prev.lines = row.lines
                }
            })
            .or_insert(row);
    }
    let mut out = Report { since, through: today, public, partial: batch.partial, lines, refreshed: util::local_now(), ..Default::default() };
    for row in unique.into_values() {
        let day = Date::of(local(row.utc));
        if day < since || day > today {
            continue;
        }
        let v = out.days.entry(day).or_default();
        v.commits += 1;
        if let Some((a, b)) = row.lines {
            v.added = v.added.saturating_add(i64::try_from(a).unwrap_or(i64::MAX));
            v.removed = v.removed.saturating_add(i64::try_from(b).unwrap_or(i64::MAX));
        } else {
            v.missing = true;
            out.partial |= lines;
        }
    }
    out
}

pub struct Update {
    generation: u64,
    report: Option<Report>,
}
#[derive(Default)]
pub struct Activity {
    report: Option<Report>,
    generation: u64,
    pub revision: u64,
    pub busy: bool,
    failed: bool,
}
impl Activity {
    pub fn reset(&mut self, clear: bool) {
        self.generation += 1;
        self.busy = false;
        self.failed = false;
        self.revision += 1;
        if clear {
            self.report = None
        }
    }
    pub fn due(&self) -> bool {
        !self.busy && self.report.as_ref().is_none_or(|r| util::local_now() - r.refreshed >= 300)
    }
    pub fn has_lines(&self) -> bool {
        self.report.as_ref().is_some_and(|r| r.lines)
    }
    pub fn request(&mut self, link: &Link, feeds: &Feeds) {
        if self.busy {
            return;
        }
        let user = feeds.github.trim().to_owned();
        if user.is_empty() || user.len() > 39 || !user.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) {
            self.failed = true;
            return;
        }
        self.busy = true;
        let generation = self.generation;
        let link = link.clone();
        let public_only = feeds.github_public;
        let need_lines = feeds.github_metric != GithubMetric::Commits;
        util::thread("github", move || {
            let today = Date::of(util::local_now());
            let since = today.add(-167);
            let report = std::panic::catch_unwind(|| {
                let signed = if public_only { None } else { signed::read(&user, since) };
                if let Some(batch) = signed {
                    Some(aggregate(batch, today, false, true, util::to_local))
                } else {
                    public::read(&user, since, need_lines).map(|b| aggregate(b, today, true, need_lines, util::to_local))
                }
            })
            .unwrap_or_default();
            link.send(Msg::Github(Update { generation, report }));
        });
    }
    pub fn finish(&mut self, update: Update) -> bool {
        if update.generation != self.generation {
            return false;
        }
        self.busy = false;
        self.revision += 1;
        self.failed = update.report.is_none();
        if let Some(report) = update.report {
            self.report = Some(report)
        }
        true
    }
    pub fn status(&self) -> String {
        if self.busy {
            return "Syncing…".into();
        }
        let Some(r) = &self.report else { return if self.failed { "Unavailable · Check GitHub access" } else { "Waiting for GitHub" }.into() };
        let source = if r.public { "Public only" } else { "GitHub CLI" };
        let status = if self.failed {
            " · Stale"
        } else if r.partial {
            " · Partial"
        } else {
            ""
        };
        let d = r.refreshed.rem_euclid(86400);
        format!("{source}{status} · {:02}:{:02}", d / 3600, d / 60 % 60)
    }
    pub fn value(&self, day: Date, metric: GithubMetric) -> Option<i64> {
        let r = self.report.as_ref()?;
        if day < r.since || day > r.through || (metric != GithubMetric::Commits && !r.lines) {
            return None;
        }
        match r.days.get(&day) {
            Some(counts) => counts.get(metric),
            None if r.partial => None,
            None => Some(0),
        }
    }
    pub fn level(&self, day: Date, metric: GithubMetric) -> u8 {
        let v = self.value(day, metric).unwrap_or_default().unsigned_abs();
        if metric == GithubMetric::Commits {
            match v {
                0 => 0,
                1 => 1,
                2..=3 => 2,
                4..=7 => 3,
                _ => 4,
            }
        } else {
            match v {
                0 => 0,
                1..=19 => 1,
                20..=99 => 2,
                100..=499 => 3,
                _ => 4,
            }
        }
    }
    pub fn total(&self, today: Date, days: i64, metric: GithubMetric) -> Option<i64> {
        let r = self.report.as_ref()?;
        if days < 1 || today > r.through || today.add(1 - days) < r.since {
            return None;
        }
        let mut sum: Option<i64> = None;
        for i in 0..days {
            let day = today.add(-i);
            if r.partial && !r.days.contains_key(&day) {
                continue;
            }
            sum = Some(sum.unwrap_or(0).saturating_add(self.value(day, metric)?));
        }
        sum
    }
    pub fn streak(&self, today: Date) -> u64 {
        // Today is still open. Preserve a streak through yesterday until midnight.
        let start = i64::from(self.value(today, GithubMetric::Commits) == Some(0));
        (start..168).take_while(|&i| self.value(today.add(-i), GithubMetric::Commits).is_some_and(|v| v > 0)).count() as u64
    }
    pub fn demo(day: Date) -> Self {
        let mut r = Report { since: day.add(-167), through: day, lines: true, refreshed: day.at(818), ..Default::default() };
        for i in 0..168 {
            let n = (i * 13 + i * i * 3 + 4) % 17;
            if n % 5 != 0 && i % 7 != 4 {
                r.days.insert(day.add(-i), Counts { commits: n % 8 + 1, added: n * 76 + 20, removed: n * 12 + i, missing: false });
            }
        }
        Self { report: Some(r), ..Default::default() }
    }
}
pub fn format(value: Option<i64>, metric: GithubMetric, compact: bool) -> String {
    let Some(n) = value else { return "—".into() };
    let sign = if n < 0 {
        "−"
    } else if n > 0 && metric == GithubMetric::Net {
        "+"
    } else {
        ""
    };
    let v = n.unsigned_abs();
    if compact && v >= 1000 {
        let (scale, suffix) = if v >= 999_500_000 {
            (1e9, "B")
        } else if v >= 999_500 {
            (1e6, "M")
        } else {
            (1e3, "k")
        };
        let units = v as f64 / scale;
        return if units < 10. { format!("{sign}{units:.1}{suffix}") } else { format!("{sign}{units:.0}{suffix}") };
    }
    let mut s = v.to_string();
    let mut i = s.len();
    while i > 3 {
        i -= 3;
        s.insert(i, ',')
    }
    format!("{sign}{s}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use GithubMetric::*;
    fn row(sha: &str, utc: i64, lines: Option<(u64, u64)>) -> Row {
        Row { sha: sha.into(), utc, lines }
    }
    #[test]
    fn time_zones_and_calendar_edges() {
        let d = Date::new(2026, 12, 28);
        let utc = parse_time("2026-12-29T02:53:40Z").unwrap();
        assert_eq!(parse_time("2026-12-28T22:53:40.123-04:00"), Some(utc));
        assert_eq!(parse_time("2026-12-29T04:53:40+02:00"), Some(utc));
        assert_eq!(iso(utc), "2026-12-29T02:53:40Z");
        assert_eq!(Date::of(utc - 14400), d);
        for bad in ["2026-02-29T02:50:25Z", "0000", "2026-03-01T24:25:00Z", "2026-03-01T01:25:00"] {
            assert!(parse_time(bad).is_none())
        }
    }
    #[test]
    fn one_commit_across_forks_and_signed_net() {
        let d = Date::new(2026, 12, 28);
        let t = d.add(1).at(170);
        let rows = vec![row("ab", t, None), row("AB", t, Some((21, 40))), row("ff", t + 10, Some((3, 4))), row("cc", t - 86400, Some((0, 6)))];
        let a = Activity { report: Some(aggregate(Batch { rows, partial: false }, d, false, true, |utc| utc - 14400)), ..Default::default() };
        assert_eq!(GithubMetric::ALL.map(|m| a.value(d, m)), [Some(2), Some(24), Some(44), Some(68), Some(-20)]);
        assert_eq!(a.total(d, 7, Net), Some(-26));
        assert_eq!(a.streak(d), 2);
        assert_eq!(a.value(d.add(-2), Commits), Some(0));
        assert_eq!(a.value(d.add(-168), Commits), None);
        assert_eq!(format(Some(-12345), Net, false), "−12,345");
        assert_eq!(format(Some(1234), Net, true), "+1.2k");
    }
    #[test]
    fn open_day_keeps_yesterdays_streak() {
        let d = Date::new(2026, 12, 28);
        let rows = vec![row("ab", d.add(-1).at(70), Some((2, 1)))];
        let a = Activity { report: Some(aggregate(Batch { rows, partial: false }, d, false, true, |u| u)), ..Default::default() };
        assert_eq!(a.streak(d), 1);
        assert_eq!(a.value(d, Commits), Some(0));
    }
    #[test]
    fn unknown_diffs_do_not_turn_into_zeros() {
        let d = Date::new(2026, 12, 28);
        let rows = vec![row("aa", d.at(0), None), row("bb", d.at(1), Some((0, 0)))];
        let report = Some(aggregate(Batch { rows, partial: false }, d, true, true, |u| u));
        let mut a = Activity::default();
        a.finish(Update { generation: 0, report });
        assert_eq!(a.value(d, Commits), Some(2));
        assert_eq!(a.value(d, Changed), None);
        assert_eq!(a.total(d, 7, Added), None);
        a.finish(Update { generation: 0, report: None });
        assert!(a.status().contains("Stale"));
        let previous = a.report.take();
        a.reset(true);
        assert!(!a.finish(Update { generation: 0, report: previous }));
        assert_eq!(a.value(d, Commits), None);
    }
}
