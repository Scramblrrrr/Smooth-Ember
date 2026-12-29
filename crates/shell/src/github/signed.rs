//! Walk branch histories as the CLI's signed-in user, including forks and private repos.
//! Each refresh rediscovers accessible repositories. Cache only by immutable head and
//! repository push time, scoped to the authenticated account.
use super::*;
use std::collections::VecDeque;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

fn query(cli: &Path, q: &str) -> Option<Value> {
    let mut p = Command::new(cli)
        .args(["api", "graphql", "--hostname", "github.com", "-f", &format!("query={q}")])
        .creation_flags(0x08000000)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let stdout = p.stdout.take()?;
    // Drain the pipe while waiting. A page of commits exceeds a Windows pipe buffer.
    let read = std::thread::spawn(move || {
        let mut buf = Vec::new();
        stdout.take(4 * 1024 * 1024).read_to_end(&mut buf).ok()?;
        Some(buf)
    });
    let start = Instant::now();
    let ok = loop {
        match p.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if start.elapsed() < Duration::from_secs(18) => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = p.kill();
                let _ = p.wait();
                break false;
            }
        }
    };
    let bytes = read.join().ok()??;
    let mut response: Value = serde_json::from_slice(&bytes).ok()?;
    if !ok && response["errors"].as_array().is_none() {
        return None;
    }
    response["data"].is_object().then(|| response["data"].take())
}

#[derive(Default)]
struct Cache {
    viewer: String,
    since: Option<Date>,
    tips: HashMap<String, (i64, Vec<(String, String)>)>,
    histories: HashMap<String, Vec<Row>>,
}
pub(super) fn read(user: &str, since: Date) -> Option<Batch> {
    let cli = std::path::PathBuf::from(std::env::var_os("ProgramFiles")?).join("GitHub CLI").join("gh.exe");
    if !cli.is_file() {
        return None;
    }
    static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);
    let mut cache = CACHE.lock().ok()?;
    let start = Instant::now();
    let mut remaining = 64;
    cache.collect(user, since, |q| {
        if remaining == 0 || start.elapsed() > Duration::from_secs(90) {
            return None;
        }
        remaining -= 1;
        query(&cli, q)
    })
}

fn quote(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}
fn next(page: &Value) -> Option<Option<String>> {
    let info = &page["pageInfo"];
    Some(if info["hasNextPage"].as_bool()? { Some(quote(info["endCursor"].as_str()?)) } else { None })
}
const PAGE: &str = "pageInfo{hasNextPage endCursor}";
type Fetch<'a> = dyn FnMut(&str) -> Option<Value> + 'a;

// Use independent cursors for each node, batching multiple branches into one request.
// Only completed pages enter the cache. Failed nodes can retry independently.
fn walk(ids: Vec<String>, selection: impl Fn(&str) -> String, fetch: &mut Fetch, mut consume: impl FnMut(&str, &[Value], bool) -> bool) -> bool {
    let mut queue: VecDeque<_> = ids.into_iter().map(|id| (id, "null".to_owned())).collect();
    let mut good = true;
    let mut bad = HashSet::new();
    for _ in 0..64 {
        if queue.is_empty() {
            break;
        }
        let group: Vec<_> = queue.drain(..queue.len().min(10)).collect();
        let mut q = "query {".to_owned();
        for (i, (id, after)) in group.iter().enumerate() {
            q += &format!("r{i}:node(id:{}){{... on {}}} ", quote(id), selection(after));
        }
        q.push('}');
        let Some(res) = fetch(&q) else { return false };
        for (i, (id, cursor)) in group.into_iter().enumerate() {
            let page = &res[format!("r{i}")]["items"];
            let (Some(nodes), Some(after)) = (page["nodes"].as_array(), next(page)) else {
                good = false;
                continue;
            };
            if !consume(&id, nodes, after.is_none() && !bad.contains(&id)) {
                bad.insert(id.clone());
                good = false;
            }
            if let Some(after) = after {
                if after == cursor {
                    good = false
                } else {
                    queue.push_back((id, after))
                }
            }
        }
    }
    good && queue.is_empty()
}
impl Cache {
    fn collect(&mut self, user: &str, since: Date, mut fetch: impl FnMut(&str) -> Option<Value>) -> Option<Batch> {
        let identity = fetch("query {viewer{login id}}")?;
        let viewer = &identity["viewer"];
        if !viewer["login"].as_str()?.eq_ignore_ascii_case(user) {
            return None;
        }
        let author = viewer["id"].as_str()?;
        if self.viewer != author || self.since.is_none_or(|d| since < d) || self.histories.values().map(Vec::len).sum::<usize>() > 100_000 {
            *self = Self { viewer: author.into(), since: Some(since), ..Default::default() };
        }
        let floor = since.add(-1).at(0);
        let mut batch = Batch::default();
        let mut repos = HashMap::new();
        for (index, source) in [
            "repositories(ownerAffiliations:[OWNER,COLLABORATOR,ORGANIZATION_MEMBER],orderBy:{field:PUSHED_AT,direction:DESC}",
            "repositoriesContributedTo(includeUserRepositories:false,contributionTypes:[COMMIT]",
        ]
        .iter()
        .enumerate()
        {
            let mut cursor = "null".to_string();
            for n in 0..32 {
                let q = format!("query {{viewer{{id items:{source},first:100,after:{cursor}){{{PAGE} nodes{{id pushedAt isEmpty}}}}}}}}");
                let result = fetch(&q);
                let viewer = result.as_ref().map(|v| &v["viewer"]);
                if let Some(id) = viewer.and_then(|v| v["id"].as_str()) {
                    if id != author {
                        return None;
                    }
                }
                let page = viewer.map(|v| &v["items"]);
                let Some(nodes) = page.and_then(|v| v["nodes"].as_array()) else {
                    if index == 0 && n == 0 {
                        return None;
                    }
                    batch.partial = true;
                    break;
                };
                let mut past = false;
                for repo in nodes {
                    if repo["isEmpty"].as_bool() == Some(true) {
                        continue;
                    }
                    let (Some(id), Some(pushed)) = (repo["id"].as_str(), repo["pushedAt"].as_str().and_then(parse_time)) else {
                        batch.partial = true;
                        continue;
                    };
                    if pushed < floor {
                        past = true;
                        continue;
                    }
                    repos.insert(id.to_string(), pushed);
                }
                if index == 0 && past {
                    break;
                }
                match page.and_then(next) {
                    Some(None) => break,
                    Some(Some(c)) if c != cursor && n < 31 => cursor = c,
                    _ => {
                        batch.partial = true;
                        break;
                    }
                }
            }
        }

        self.tips.retain(|id, (stamp, _)| repos.get(id) == Some(stamp));
        let mut pending = HashMap::<String, Vec<(String, String)>>::new();
        let mut ids: Vec<_> = repos.keys().filter(|id| !self.tips.contains_key(*id)).cloned().collect();
        ids.sort_by_key(|id| std::cmp::Reverse(repos[id]));
        batch.partial |= !walk(
            ids,
            |after| format!("Repository{{items:refs(refPrefix:\"refs/heads/\",first:100,after:{after}){{{PAGE} nodes{{target{{... on Commit{{id oid committedDate}}}}}}}}}}"),
            &mut fetch,
            |id, nodes, done| {
                let tips = pending.entry(id.to_owned()).or_default();
                let mut valid = true;
                for node in nodes {
                    let c = &node["target"];
                    let (Some(commit), Some(oid), Some(date)) = (c["id"].as_str(), c["oid"].as_str().filter(|s| valid_sha(s)), c["committedDate"].as_str().and_then(parse_time)) else {
                        valid = false;
                        continue;
                    };
                    if date >= floor {
                        tips.push((commit.to_owned(), oid.to_owned()))
                    }
                }
                if done && valid {
                    self.tips.insert(id.to_owned(), (repos[id], tips.clone()));
                }
                valid
            },
        );
        let mut heads = HashMap::new();
        for (id, (_, tips)) in &self.tips {
            pending.remove(id);
            for (commit, sha) in tips {
                heads.insert(commit.clone(), sha.clone());
            }
        }
        for tips in pending.into_values() {
            for (commit, sha) in tips {
                heads.insert(commit, sha);
            }
        }
        let mut seen = HashSet::new();
        let mut history = HashMap::<String, Vec<Row>>::new();
        let mut ids = Vec::new();
        for (id, sha) in &heads {
            if !seen.insert(sha.clone()) {
                continue;
            }
            if let Some(rows) = self.histories.get(sha) {
                batch.rows.extend_from_slice(rows);
            } else {
                ids.push(id.clone());
            }
        }
        self.histories.retain(|sha, _| seen.contains(sha));
        let author = quote(author);
        let start = quote(&iso(floor));
        batch.partial |= !walk(
            ids,
            |after| format!("Commit{{items:history(first:100,after:{after},author:{{id:{author}}},since:{start}){{{PAGE} nodes{{oid authoredDate additions deletions}}}}}}"),
            &mut fetch,
            |id, nodes, done| {
                let rows = history.entry(id.to_owned()).or_default();
                let mut valid = true;
                for c in nodes {
                    let (Some(sha), Some(utc)) = (c["oid"].as_str().filter(|s| valid_sha(s)), c["authoredDate"].as_str().and_then(parse_time)) else {
                        valid = false;
                        continue;
                    };
                    let lines = c["additions"].as_u64().zip(c["deletions"].as_u64());
                    valid &= lines.is_some();
                    rows.push(Row { sha: sha.to_owned(), utc, lines });
                }
                if done && valid {
                    self.histories.insert(heads[id].clone(), rows.clone());
                }
                valid
            },
        );
        batch.rows.extend(history.into_values().flatten());
        Some(batch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const WHEN: &str = "2026-12-28T23:00:00Z";
    fn page(nodes: Value, more: bool) -> Value {
        json!({"nodes":nodes,"pageInfo":{"hasNextPage":more,"endCursor":"end"}})
    }
    fn sample(q: &str) -> Option<Value> {
        if q.contains("login") {
            return Some(json!({"viewer":{"id":"user1","login":"demo"}}));
        }
        if q.contains("repositoriesContributedTo") {
            return Some(json!({"viewer":{"id":"user1","items":page(json!([]),false)}}));
        }
        if q.contains("repositories(") {
            assert!(!q.contains("isFork"));
            return Some(json!({"viewer":{"id":"user1","items":page(json!([{"id":"fork","pushedAt":WHEN,"isEmpty":false}]),false)}}));
        }
        if q.contains("refs(") {
            assert!(q.contains("refs/heads/"));
            return Some(
                json!({"r0":{"items":page(json!([{"target":{"id":"c1","oid":"a".repeat(40),"committedDate":WHEN}},{"target":{"id":"c2","oid":"b".repeat(40),"committedDate":WHEN}}]),false)}}),
            );
        }
        assert!(q.contains("author:{id:\"user1\"}") && q.contains("additions deletions"));
        let commit = json!({"oid":"a".repeat(40),"authoredDate":WHEN,"additions":8,"deletions":4});
        if q.contains("after:\"end\"") {
            let another = json!({"oid":"c".repeat(40),"authoredDate":WHEN,"additions":0,"deletions":12});
            Some(json!({"r0":{"items":page(json!([another]),false)}}))
        } else {
            Some(json!({"r0":{"items":page(json!([commit]),true)},"r1":{"items":page(json!([commit]),false)}}))
        }
    }
    #[test]
    fn walks_fork_branches_paginates_and_reuses_unchanged_heads() {
        let mut cache = Cache::default();
        let day = Date::new(2026, 12, 28);
        for pass in 0..2 {
            let mut calls = 0;
            let batch = cache
                .collect("Demo", day, |q| {
                    calls += 1;
                    sample(q)
                })
                .unwrap();
            assert!(!batch.partial);
            let r = aggregate(batch, day, false, true, |x| x);
            assert_eq!(r.days[&day].commits, 2);
            assert_eq!(r.days[&day].removed, 16);
            assert_eq!(calls, if pass == 0 { 6 } else { 3 });
        }
    }
    #[test]
    fn mismatched_login_never_reads_repos() {
        assert!(Cache::default()
            .collect("other", Date::new(2026, 12, 28), |q| {
                assert!(q.contains("login"));
                sample(q)
            })
            .is_none());
    }
    #[test]
    fn missing_ref_data_is_partial_and_retryable() {
        let mut cache = Cache::default();
        let day = Date::new(2026, 12, 28);
        let incomplete = cache.collect("demo", day, |q| if q.contains("refs(") { None } else { sample(q) }).unwrap();
        assert!(incomplete.partial);
        assert!(cache.tips.is_empty());
        assert!(!cache.collect("demo", day, sample).unwrap().partial);
    }
}
