//! Only quota data. Never open a profile database, chat, or sign-in file.
use serde_json::Value;
use smooth_core::date::DAY;
use smooth_core::usage::{moment, Plan, Window};
use std::{env, fs, path::Path, time::UNIX_EPOCH};

const WEEK: i64 = 7 * DAY;

fn percent(v: &Value) -> Option<f32> {
    let n = v.as_f64().or_else(|| v.as_str()?.parse().ok())?;
    // Dashboard and desktop cache both report percentages, including values below 1%.
    (n.is_finite() && n >= 0.0).then_some(n.min(100.0) as f32)
}

fn plan(id: &str, name: &str, windows: Vec<Window>, seen: i64) -> Plan {
    Plan { id: id.into(), name: name.into(), maker: name.into(), windows, seen, ..Plan::default() }
}

fn cursor_plan(fields: &Value, total_key: &str, start: &Value, end: &Value, seen: i64, now: i64) -> Option<Plan> {
    let resets_at = moment(end).unwrap_or_default();
    if (!end.is_null() && resets_at <= now) || (resets_at == 0 && now - seen > DAY) {
        return None;
    }
    let length = moment(start).filter(|&t| t > 0 && t < resets_at).map_or(0, |t| resets_at - t);
    // Smooth gives an unlabeled (whole-plan) window priority over the two sublimits.
    let mut windows: Vec<_> = [(total_key, ""), ("autoPercentUsed", "Cursor Models"), ("apiPercentUsed", "Other Models")]
        .into_iter()
        .filter_map(|(key, label)| Some(Window { label: label.into(), used: percent(&fields[key])?, resets_at, length }))
        .collect();
    if !windows.iter().any(|w| w.label.is_empty()) {
        let number = |v: &Value| v.as_f64().or_else(|| v.as_str()?.parse().ok()).filter(|x| x.is_finite() && *x >= 0.);
        if let (Some(used), Some(limit)) = (number(&fields["used"]), number(&fields["limit"]).filter(|n| *n > 0.)) {
            windows.insert(0, Window { label: String::new(), used: (100. * used / limit).min(100.) as f32, resets_at, length });
        }
    }
    (!windows.is_empty()).then(|| plan("cursor", "Cursor", windows, seen))
}

fn weekly(used: &Value, end: &Value, seen: i64, now: i64, shared: bool) -> Option<Plan> {
    let resets_at = moment(end)?;
    if resets_at <= now || seen < resets_at - WEEK - 300 {
        return None;
    }
    let w = Window { label: String::new(), used: percent(used)?, resets_at, length: WEEK };
    let (id, name) = if shared { ("cursor-grok", "Cursor + Grok Bot") } else { ("grokbot", "Grok Bot") };
    Some(plan(id, name, vec![w], seen))
}

fn sand(status: &Value, now: i64) -> Option<Plan> {
    if status["usesPooledEnterpriseAllowance"] == true {
        return None;
    }
    let paid = status["includedLimitZero"].as_bool().map(|zero| !zero).or_else(|| status["hasNonZeroIncludedLimit"].as_bool());
    let trial = moment(&status["sandTrialExpiresAt"]).is_some_and(|t| t > now);
    if paid != Some(true) && trial {
        // A trial's expiry does not replenish it.
        let w = Window { label: "Trial".into(), used: percent(&status["usagePercent"])?, resets_at: 0, length: 0 };
        return Some(plan("grokbot", "Grok Bot", vec![w], now));
    }
    if paid == Some(false) {
        return None;
    }
    weekly(&status["usagePercent"], &status["nextResetTimestampUtc"], now, now, status["isUnified"] == true)
}

/// The two dashboard payloads are independent. A unified account's weekly
/// allowance replaces its legacy monthly plan instead of counting both.
pub fn dashboard(cursor: &Value, grok: &Value, now: i64) -> Vec<Plan> {
    let mut bot = sand(grok, now);
    if cursor["isUnified"] == true {
        if let Some(plan) = bot.as_mut().filter(|p| p.windows.iter().any(|w| w.length == WEEK)) {
            plan.id = "cursor-grok".into();
            plan.name = "Cursor + Grok Bot".into();
            plan.maker = plan.name.clone();
        }
    }
    if bot.as_ref().is_some_and(|p| p.id == "cursor-grok") {
        return bot.into_iter().collect();
    }
    cursor_plan(&cursor["individualUsage"]["plan"], "totalPercentUsed", &cursor["billingCycleStart"], &cursor["billingCycleEnd"], now, now).into_iter().chain(bot).collect()
}

/// Windows Grok Bot uses lowercase, unpadded base32 slice keys. Match the
/// complete type of the slice before opening any file in this directory.
fn usage_slice(stem: &str) -> bool {
    let mut decoded = Vec::with_capacity(stem.len());
    let (mut buffer, mut bits) = (0u16, 0);
    for c in stem.bytes() {
        let value = match c {
            b'a'..=b'z' => c - b'a',
            b'2'..=b'7' => c - b'2' + 26,
            _ => return false,
        };
        buffer = (buffer << 5) | u16::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            decoded.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    bits < 5
        && buffer == 0
        && decoded
            .strip_prefix(b"sand.client.slice.account.")
            .and_then(|tail| tail.strip_suffix(b".weekly-usage.cache"))
            .is_some_and(|id| !id.is_empty() && !id.contains(&b'/') && !id.contains(&b'\\'))
}

fn read_json(path: &Path) -> Option<(Value, i64)> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return None;
    }
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    Some((serde_json::from_slice(&fs::read(path).ok()?).ok()?, modified))
}

fn cached(root: &Value, modified: i64, now: i64) -> Option<Plan> {
    let value = &root["value"];
    let reading = &value["reading"];
    let usage = &reading["usage"];
    if value["kind"] != "present" || usage["usesPooledEnterpriseAllowance"] == true {
        return None;
    }
    let seen = moment(&reading["readAtMs"]).unwrap_or(modified);
    if seen > now + 300 {
        return None;
    }
    weekly(&usage["percentUsed"], &usage["nextResetMs"], seen, now, false)
}

fn latest_bot(now: i64) -> Option<Plan> {
    let dir = std::path::PathBuf::from(env::var_os("APPDATA")?).join("Grok Bot").join("sand-client-persistence");
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != "blob" || !usage_slice(path.file_stem()?.to_str()?) {
                return None;
            }
            let (root, modified) = read_json(&path)?;
            cached(&root, modified, now)
        })
        .max_by_key(|p| p.seen)
}

/// Optional bcharleson/grokbot-usage-cli sanitized ledger. Never invoke the
/// CLI or read its credentials. SuperGrok is a distinct product.
fn ledger(root: &Value, modified: i64, now: i64, cursor: bool, grok: bool) -> Vec<Plan> {
    let seen = moment(&root["asOf"]).unwrap_or(modified);
    let mut plans = Vec::new();
    if seen > now + 300 || seen <= 0 {
        return plans;
    }
    let c = &root["cursor"];
    if cursor && c["error"].is_null() {
        plans.extend(cursor_plan(c, "planPercentUsed", &c["cycleStart"], &c["cycleEnd"], seen, now));
    }
    let g = &root["grokbot"];
    if grok && g["error"].is_null() && g["hasIncludedAllowance"] != false {
        plans.extend(weekly(&g["weeklyPercentUsed"], &g["resetsAt"], seen, now, false));
    }
    plans
}

pub fn plans(cursor: bool, grok: bool) -> Vec<Plan> {
    if !cursor && !grok {
        return Vec::new();
    }
    let now = smooth_platform::util::now();
    let mut out = env::var_os("USERPROFILE")
        .and_then(|home| read_json(&Path::new(&home).join(".grokbot-usage").join("latest.json")))
        .map_or_else(Vec::new, |(root, modified)| ledger(&root, modified, now, cursor, grok));
    if grok {
        out.extend(latest_bot(now));
    }
    smooth_core::usage::merge(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_800_000_000;

    fn summary() -> Value {
        json!({"individualUsage":{"plan":{"totalPercentUsed":32,"autoPercentUsed":62,"apiPercentUsed":0.71}},
            "billingCycleStart": NOW - DAY, "billingCycleEnd": NOW + 29 * DAY})
    }

    #[test]
    fn dashboard_preserves_independent_windows_and_unifies_only_when_explicit() {
        let mut status = json!({"usagePercent":71, "nextResetTimestampUtc": (NOW + DAY) * 1000, "hasNonZeroIncludedLimit":true});
        let plans = dashboard(&summary(), &status, NOW);
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].id, "cursor");
        let windows = &plans[0].windows;
        assert_eq!(windows[0].length, 30 * DAY);
        assert_eq!(windows.iter().map(|w| w.used).collect::<Vec<_>>(), [32.0, 62.0, 0.71]);
        assert_eq!(plans[1].id, "grokbot");
        assert_eq!(plans[1].windows[0].resets_at, NOW + DAY);
        status["isUnified"] = json!(true);
        let shared = dashboard(&summary(), &status, NOW);
        assert_eq!(shared.len(), 1);
        assert_eq!(shared[0].id, "cursor-grok");
        assert_eq!(shared[0].windows[0].used, 71.0);
    }

    #[test]
    fn trial_is_distinct_from_recurring_and_pooled_allowances() {
        let mut status = json!({"usagePercent":100,"includedLimitZero":true,"hasNonZeroIncludedLimit":true,
            "nextResetTimestampUtc":NOW + DAY,"sandTrialExpiresAt":NOW + 60});
        assert_eq!(sand(&status, NOW).unwrap().windows[0].resets_at, 0);
        assert!(sand(&status, NOW + 60).is_none());
        status["usesPooledEnterpriseAllowance"] = json!(true);
        assert!(sand(&status, NOW).is_none());
        assert!(dashboard(&Value::Null, &Value::Null, NOW).is_empty());
    }

    #[test]
    fn only_known_weekly_cache_names_and_current_readings_are_eligible() {
        // sand.client.slice.account.example.weekly-usage.cache
        let key = "onqw4zbomnwgszlooqxhg3djmnss4yldmnxxk3tufzsxqylnobwgkltxmvsww3dzfv2xgylhmuxggyldnbsq";
        assert!(usage_slice(key));
        assert!(!usage_slice(&key[1..]));
        assert!(!usage_slice(&format!("{key}a")));
        let mut root = json!({"value":{"kind":"present","reading":{"readAtMs": (NOW - 30) * 1000,
            "usage":{"percentUsed":0.77, "nextResetMs": (NOW + 50) * 1000}}}});
        let p = cached(&root, NOW, NOW).unwrap();
        assert_eq!(p.seen, NOW - 30);
        assert_eq!(p.windows[0].used, 0.77);
        assert!(cached(&root, NOW, NOW + 50).is_none());
        root["value"]["reading"]["readAtMs"] = json!((NOW + DAY) * 1000);
        assert!(cached(&root, NOW, NOW).is_none());
    }

    #[test]
    fn ledger_obeys_source_selection_and_does_not_substitute_supergrok() {
        let source = json!({"asOf":"2027-01-15T08:00:00+00:00",
            "cursor":{"planPercentUsed":0,"cycleEnd":NOW + DAY},
            "grokbot":{"error":"offline"},
            "supergrok":{"weeklyPercentUsed":95,"resetsAt":NOW + DAY}});
        let result = ledger(&source, 0, NOW, true, true);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].seen, NOW);
        assert_eq!(result[0].windows[0].used, 0.0);
        assert!(ledger(&source, 0, NOW, false, true).is_empty());
        assert!(ledger(&source, 0, NOW + DAY, true, true).is_empty());
    }
}
