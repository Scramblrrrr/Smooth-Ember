//! Anonymous GitHub activity. Search alone misses work on non-default
//! branches and forks, so walk the actual branch tips of active owned repos.
use super::*;
use std::sync::{LazyLock, Mutex};

#[derive(Default)]
struct Cache {
    calls: Vec<i64>,
    user: String,
    since: Option<Date>,
    // Only keep public identifiers and numbers. Never retain messages or patches.
    tips: HashMap<String, (i64, Vec<String>)>,
    pages: Pages,
    lines: HashMap<String, (u64, u64)>,
}

pub(super) fn read(user: &str, since: Date, need_lines: bool) -> Option<Batch> {
    static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);
    let mut cache = CACHE.lock().ok()?;
    cache.collect(user, since, need_lines, util::now(), |path| {
        let body = smooth_platform::web::get(&format!("https://api.github.com{path}")).ok()?;
        serde_json::from_str(&body).ok()
    })
}

type Found = HashMap<String, (String, Row)>;

#[derive(Clone, Copy)]
enum Request {
    Discovery,
    History,
    Stats,
}

fn commit(v: &Value) -> Option<Row> {
    let sha = v["sha"].as_str().filter(|s| valid_sha(s))?;
    let utc = parse_time(v["commit"]["author"]["date"].as_str()?)?;
    Some(Row { sha: sha.to_owned(), utc, lines: None })
}

fn stats(v: &Value) -> Option<(u64, u64)> {
    Some((v["stats"]["additions"].as_u64()?, v["stats"]["deletions"].as_u64()?))
}

type Get<'a> = dyn FnMut(&str, Request) -> Option<Value> + 'a;

// Returns whether the page has gaps and whether another page is available.
fn search_page(user: &str, start: Date, page: usize, get: &mut Get<'_>, found: &mut Found) -> Option<(bool, bool)> {
    let path = format!("/search/commits?q=author:{user}%20author-date:%3E%3D{}&sort=author-date&order=desc&per_page=100&page={page}", start.key());
    let result = get(&path, if page == 1 { Request::Discovery } else { Request::History })?;
    let items = result["items"].as_array()?;
    let total = result["total_count"].as_u64()?;
    let mut incomplete = result["incomplete_results"].as_bool() != Some(false) || total > 1000;
    for item in items {
        match (item["repository"]["full_name"].as_str().filter(|s| valid_repo(s)), commit(item)) {
            (Some(repo), Some(row)) => {
                found.insert(row.sha.clone(), (repo.to_owned(), row));
            }
            _ => incomplete = true,
        }
    }
    let more = (page - 1) * 100 + items.len() < total as usize;
    incomplete |= more && items.len() < 100;
    Some((incomplete, more && items.len() == 100))
}

fn branch_tips(repo: &str, get: &mut Get<'_>) -> (Vec<String>, bool) {
    let mut heads = Vec::new();
    let mut complete = true;
    for page in 1.. {
        let path = format!("/repos/{repo}/branches?per_page=100&page={page}");
        let Some(Value::Array(branches)) = get(&path, Request::History) else {
            return (heads, false);
        };
        for branch in &branches {
            if let Some(sha) = branch["commit"]["sha"].as_str().filter(|s| valid_sha(s)) {
                heads.push(sha.to_owned());
            } else {
                complete = false;
            }
        }
        if branches.len() < 100 {
            break;
        }
    }
    (heads, complete)
}

type Pages = HashMap<(String, usize), Vec<Row>>;

fn add_history(repo: &str, sha: &str, user: &str, start: Date, get: &mut Get<'_>, pages: &mut Pages, found: &mut Found) -> bool {
    for page in 1.. {
        let rows = match pages.entry((sha.to_owned(), page)) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let path = format!("/repos/{repo}/commits?sha={sha}&author={user}&since={}&per_page=100&page={page}", iso(start.at(0)));
                let Some(Value::Array(commits)) = get(&path, Request::History) else { return false };
                let Some(rows) = commits.iter().map(commit).collect::<Option<Vec<_>>>() else { return false };
                entry.insert(rows)
            }
        };
        for row in rows.iter() {
            found.entry(row.sha.clone()).or_insert_with(|| (repo.to_owned(), row.clone()));
        }
        if rows.len() < 100 {
            break;
        }
    }
    true
}

impl Cache {
    fn collect(&mut self, user: &str, since: Date, need_lines: bool, now: i64, mut fetch: impl FnMut(&str) -> Option<Value>) -> Option<Batch> {
        if user.is_empty() || user.len() > 39 || !user.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) {
            return None;
        }
        if !self.user.eq_ignore_ascii_case(user) || self.since.is_none_or(|start| since < start) || self.pages.len() > 512 || self.lines.len() > 20_000 {
            *self = Self { calls: std::mem::take(&mut self.calls), user: user.to_owned(), since: Some(since), ..Default::default() };
        }
        let Self { calls, tips, pages, lines, .. } = self;
        // Keep some headroom for other anonymous requests from this IP. Reserve
        // the last twelve calls for fresh search and repo discovery over the hour.
        calls.retain(|&t| now - t < 3600);
        let mut remaining = 16;
        let mut failures = 0;
        let mut get = |path: &str, kind: Request| {
            let cap = match kind {
                Request::Discovery => 54,
                Request::History if need_lines => 38,
                Request::History | Request::Stats => 42,
            };
            if remaining == 0 || failures >= 3 || calls.len() >= cap || (matches!(kind, Request::History) && need_lines && remaining <= 4) {
                return None;
            }
            calls.push(now);
            remaining -= 1;
            let reply = fetch(path);
            failures += usize::from(reply.is_none());
            reply
        };

        // Widen by a day for time zones. The parent bins the result in local time.
        let start = since.add(-1);
        let mut found = Found::new();
        let mut partial = false;
        let mut available = false;
        let mut more_search = false;
        if let Some((incomplete, more)) = search_page(user, start, 1, &mut get, &mut found) {
            available = true;
            partial |= incomplete;
            more_search = more;
        } else {
            partial = true;
        }

        let mut active = Vec::new();
        let mut missing_repos = false;
        'repos: for page in 1.. {
            let path = format!("/users/{user}/repos?type=owner&sort=pushed&direction=desc&per_page=100&page={page}");
            let Some(Value::Array(repos)) = get(&path, if page == 1 { Request::Discovery } else { Request::History }) else {
                partial = true;
                missing_repos = true;
                break;
            };
            available = true;
            for repo in &repos {
                let Some(name) = repo["full_name"].as_str().filter(|s| valid_repo(s)) else {
                    partial = true;
                    continue;
                };
                let Some(pushed) = repo["pushed_at"].as_str().and_then(parse_time) else {
                    partial = true;
                    continue;
                };
                if pushed < start.at(0) {
                    break 'repos;
                }
                active.push((name.to_owned(), pushed));
            }
            if repos.len() < 100 {
                break;
            }
        }
        if !available {
            return None;
        }
        // Search can also reveal collaborations outside the user's own repos.
        // These have no push timestamp in the owner listing, so recheck hourly.
        let external = |repo: &str| repo.split_once('/').is_some_and(|(owner, _)| !owner.eq_ignore_ascii_case(user));
        let mut listed: HashSet<_> = active.iter().map(|(repo, _)| repo.clone()).collect();
        let mut collaborations: Vec<_> = found.values().filter(|(repo, _)| external(repo)).collect();
        collaborations.sort_unstable_by_key(|(_, row)| std::cmp::Reverse(row.utc));
        for (repo, _) in collaborations {
            if listed.insert(repo.clone()) {
                active.push((repo.clone(), now.div_euclid(3600) * 3600));
            }
        }
        if missing_repos {
            // Do not drop the user's known fork activity on a transient failure.
            active.extend(tips.iter().filter(|(name, _)| !listed.contains(*name)).map(|(name, (stamp, _))| (name.clone(), *stamp)));
        } else {
            tips.retain(|name, _| listed.contains(name));
        }
        for (repo, pushed) in active {
            // An unchanged repository needs no further requests. A changed one
            // can still reuse every immutable history page rooted at an old tip.
            let mut fallback = vec![];
            if tips.get(&repo).is_none_or(|(stamp, _)| *stamp != pushed) {
                let (heads, complete) = branch_tips(&repo, &mut get);
                if complete {
                    tips.insert(repo.clone(), (pushed, heads));
                } else {
                    partial = true;
                    fallback = heads;
                }
            }
            // Retain the previous snapshot on a transient failure, and include
            // newly discovered branches even if pagination was interrupted.
            let cached = tips.get(&repo).into_iter().flat_map(|(_, heads)| heads);
            for sha in cached.chain(&fallback) {
                partial |= !add_history(&repo, sha, user, start, &mut get, pages, &mut found);
            }
        }

        for page in 2..=10 {
            if !more_search {
                break;
            }
            let Some((incomplete, more)) = search_page(user, start, page, &mut get, &mut found) else { break };
            partial |= incomplete;
            more_search = more;
        }
        partial |= more_search || found.values().any(|(repo, _)| external(repo) && !listed.contains(repo));
        let mut rows: Vec<_> = found.into_values().filter(|(_, row)| Date::of(util::to_local(row.utc)) >= since).collect();
        rows.sort_unstable_by_key(|(_, row)| std::cmp::Reverse(row.utc));
        if need_lines {
            for (repo, row) in &mut rows {
                if let Some(counts) = lines.get(&row.sha) {
                    row.lines = Some(*counts);
                } else if let Some(counts) = get(&format!("/repos/{repo}/commits/{}?per_page=1", row.sha), Request::Stats).as_ref().and_then(stats) {
                    lines.insert(row.sha.clone(), counts);
                    row.lines = Some(counts);
                } else {
                    partial = true;
                }
            }
        }
        Some(Batch { rows: rows.into_iter().map(|(_, row)| row).collect(), partial })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const USER: &str = "sample";
    const DATE: &str = "2026-12-28T12:00:00Z";

    fn start() -> Date {
        Date::new(2026, 12, 1)
    }

    fn item(id: char) -> Value {
        json!({ "sha": id.to_string().repeat(40), "commit": {"author":{"date":DATE}}, "repository":{"full_name":"sample/project"} })
    }

    fn search(items: Vec<Value>) -> Value {
        json!({"incomplete_results":false, "total_count":items.len(), "items": items})
    }

    #[test]
    fn fork_only_commit_shared_history_and_immutable_cache() {
        let mut cache = Cache::default();
        let mut details = 0;
        let mut requests = vec![];
        let mut fixture = |path: &str| {
            requests.push(path.to_owned());
            Some(if path.starts_with("/search/commits?") {
                search(vec![item('a')])
            } else if path.starts_with("/users/sample/repos?") {
                json!([{"full_name":"sample/fork","fork":true,"pushed_at":DATE,"size":0}])
            } else if path.starts_with("/repos/sample/fork/branches?") {
                json!([{"commit":{"sha":"b".repeat(40)}},{"commit":{"sha":"b".repeat(40)}}])
            } else if path.starts_with("/repos/sample/fork/commits?sha=") {
                assert!(path.contains("&author=sample&"));
                json!([item('b'), item('a')])
            } else {
                details += 1;
                assert!(path.contains("/commits/"));
                json!({"stats":{"additions":7,"deletions":3}})
            })
        };
        let first = cache.collect(USER, start(), false, 0, &mut fixture).unwrap();
        assert!(!first.partial);
        assert_eq!(first.rows.len(), 2);
        assert!(first.rows.iter().all(|r| r.lines.is_none()));
        for now in [300, 600] {
            let batch = cache.collect(USER, start(), true, now, &mut fixture).unwrap();
            assert!(!batch.partial);
            assert_eq!(batch.rows.len(), 2);
            assert!(batch.rows.iter().all(|r| r.lines == Some((7, 3))));
        }
        assert_eq!(details, 2);
        assert_eq!(requests.iter().filter(|p| p.contains("/branches?")).count(), 1);
        assert_eq!(requests.iter().filter(|p| p.contains("commits?sha=")).count(), 1);
    }

    #[test]
    fn public_collaboration_branches_are_included() {
        let mut cache = Cache::default();
        let batch = cache
            .collect(USER, start(), false, 0, |path| {
                if path.starts_with("/search/") {
                    let mut first = item('a');
                    first["repository"]["full_name"] = json!("group/project");
                    return Some(search(vec![first]));
                }
                if path.starts_with("/users/") {
                    return Some(json!([]));
                }
                assert!(path.starts_with("/repos/group/project/"));
                if path.contains("/branches?") {
                    return Some(json!([{"commit":{"sha":"b".repeat(40)}}]));
                }
                Some(json!([item('b')]))
            })
            .unwrap();
        assert!(!batch.partial);
        assert_eq!(batch.rows.len(), 2);
    }

    #[test]
    fn changed_tip_is_refreshed_and_failed_discovery_retains_fork_history() {
        let mut cache = Cache::default();
        for (pass, id) in ['b', 'c', 'c'].into_iter().enumerate() {
            let batch = cache
                .collect(USER, start(), false, pass as i64 * 300, |path| {
                    if path.starts_with("/search/") {
                        return Some(search(vec![]));
                    }
                    if pass == 2 {
                        return None;
                    }
                    if path.starts_with("/users/") {
                        let stamp = format!("2026-12-2{}T12:00:00Z", pass + 1);
                        return Some(json!([{"full_name":"sample/fork","fork":true,"pushed_at":stamp}]));
                    }
                    if path.contains("/branches?") {
                        return Some(json!([{"commit":{"sha":id.to_string().repeat(40)}}]));
                    }
                    Some(json!([item(id)]))
                })
                .unwrap();
            assert_eq!(batch.partial, pass == 2);
            assert_eq!(batch.rows.len(), 1);
            assert_eq!(batch.rows[0].sha, id.to_string().repeat(40));
        }
    }

    #[test]
    fn detail_budget_prioritizes_newest_commits_and_resumes_next_pass() {
        let mut cache = Cache::default();
        for pass in 0..2 {
            let batch = cache
                .collect(USER, start(), true, pass * 300, |path| {
                    if path.starts_with("/search/") {
                        let items = (1..=20)
                            .map(|d| {
                                let mut v = item('a');
                                v["sha"] = json!(format!("{d:040x}"));
                                v["commit"]["author"]["date"] = json!(format!("2026-12-{d:02}T12:00:00Z"));
                                v
                            })
                            .collect();
                        Some(search(items))
                    } else if path.starts_with("/users/") {
                        Some(json!([]))
                    } else {
                        Some(json!({"stats":{"additions":2,"deletions":1}}))
                    }
                })
                .unwrap();
            assert_eq!(batch.partial, pass == 0);
            assert_eq!(batch.rows[0].sha, format!("{:040x}", 20));
            assert_eq!(batch.rows[0].lines, Some((2, 1)));
            assert_eq!(batch.rows.iter().filter(|r| r.lines.is_some()).count(), if pass == 0 { 14 } else { 20 });
        }
    }

    #[test]
    fn missing_pages_and_stats_are_never_complete_or_zero() {
        let mut cache = Cache::default();
        let batch = cache.collect(USER, start(), true, 0, |p| p.starts_with("/search/").then(|| search(vec![item('a')]))).unwrap();
        assert!(batch.partial);
        assert_eq!(batch.rows[0].lines, None);
        assert!(cache.collect(USER, start(), false, 300, |_| None).is_none());
    }

    #[test]
    fn rate_budget_is_shared_across_user_changes_and_expires() {
        let mut cache = Cache::default();
        let mut calls = 0;
        let mut fixture = |p: &str| {
            calls += 1;
            Some(if p.starts_with("/search/") { search(vec![]) } else { json!([]) })
        };
        for i in 0..40 {
            cache.collect(&format!("user{i}"), start(), false, 0, &mut fixture);
        }
        assert_eq!(calls, 54);
        assert!(cache.collect(USER, start(), false, 3600, |p| Some(if p.starts_with("/search/") { search(vec![]) } else { json!([]) })).is_some());
    }

    #[test]
    fn unsafe_identifiers_cannot_build_request_paths() {
        let mut cache = Cache::default();
        assert!(cache.collect("user?x", start(), true, 0, |_| panic!("network")).is_none());
        let batch = cache
            .collect(USER, start(), true, 0, |p| {
                Some(if p.starts_with("/search/") {
                    search(vec![json!({"commit":{"author":{"date":DATE}}, "sha":"a".repeat(40), "repository":{"full_name":"bad/../../path"}})])
                } else if p.starts_with("/users/") {
                    json!([{"full_name":"sample/fork?token=bad","pushed_at":DATE}])
                } else {
                    panic!("unsafe path")
                })
            })
            .unwrap();
        assert!(batch.partial);
        assert!(batch.rows.is_empty());
    }
}
