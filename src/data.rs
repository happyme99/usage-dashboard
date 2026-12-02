use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, Seek, SeekFrom},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use walkdir::WalkDir;

pub fn now() -> f64 {
    Utc::now().timestamp_millis() as f64 / 1000.0
}
pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}
pub fn read_json(path: &Path) -> Value {
    File::open(path)
        .ok()
        .and_then(|f| serde_json::from_reader(f).ok())
        .unwrap_or(Value::Null)
}
fn num(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_str()?.parse().ok()).unwrap_or(0)
}
fn timestamp(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite()).or_else(|| {
        DateTime::parse_from_rfc3339(v.as_str()?)
            .ok()
            .map(|d| d.timestamp_millis() as f64 / 1000.0)
    })
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Bucket {
    pub input: u64,
    pub cached: u64,
    pub cache_write: u64,
    pub output: u64,
    pub reasoning: u64,
    pub total: u64,
    pub turns: u64,
    pub cache_hit_pct: Option<f64>,
}
impl Bucket {
    fn add(&mut self, e: &Turn) {
        self.input += e.tokens[0];
        self.cached += e.tokens[1];
        self.cache_write += e.tokens[2];
        self.output += e.tokens[3];
        self.reasoning += e.tokens[4];
        self.total += e.tokens[..4].iter().sum::<u64>();
        self.turns += 1;
        let input = self.input + self.cached + self.cache_write;
        self.cache_hit_pct =
            (input > 0).then(|| (1000.0 * self.cached as f64 / input as f64).round() / 10.0);
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Quota {
    pub label: String,
    pub used_percent: Option<f64>,
    pub resets_at: Option<f64>,
    pub window_minutes: u64,
}
fn quota(label: &str, value: &Value, percent: &str, reset: &str, minutes: u64) -> Option<Quota> {
    value.as_object()?;
    Some(Quota {
        label: label.into(),
        used_percent: value[percent].as_f64().filter(|n| n.is_finite()),
        resets_at: timestamp(&value[reset]),
        window_minutes: minutes,
    })
}
#[derive(Clone, Debug, Serialize)]
pub struct Provider {
    pub name: String,
    pub key: String,
    pub plan: String,
    pub active_procs: usize,
    pub last_active: Option<f64>,
    pub active_model: String,
    pub quota_source: String,
    pub quota_note: String,
    pub primary_quota: Option<Quota>,
    pub secondary_quota: Option<Quota>,
    pub extra_quotas: Vec<Quota>,
    pub tokens_5h: Bucket,
    pub tokens_24h: Bucket,
    pub tokens_7d: Bucket,
    pub hourly_tokens: [u64; 24],
    #[serde(skip)]
    pub quota_at: f64,
}
impl Provider {
    pub fn new(key: &str) -> Self {
        Self {
            name: if key == "claude" {
                "Claude Code"
            } else {
                "Codex CLI"
            }
            .into(),
            key: key.into(),
            plan: if key == "codex" {
                "ChatGPT".into()
            } else {
                String::new()
            },
            active_procs: 0,
            last_active: None,
            active_model: String::new(),
            quota_source: "local".into(),
            quota_note: String::new(),
            primary_quota: None,
            secondary_quota: None,
            extra_quotas: vec![],
            tokens_5h: Bucket::default(),
            tokens_24h: Bucket::default(),
            tokens_7d: Bucket::default(),
            hourly_tokens: [0; 24],
            quota_at: 0.0,
        }
    }
    pub fn bucket(&self, window: usize) -> &Bucket {
        match window {
            1 => &self.tokens_24h,
            2 => &self.tokens_7d,
            _ => &self.tokens_5h,
        }
    }
    fn add(&mut self, e: &Turn, current: f64) {
        if e.at > self.last_active.unwrap_or(0.0) {
            self.last_active = Some(e.at);
            if !e.model.is_empty() {
                self.active_model = e.model.clone();
            }
        }
        if current - e.at <= 7.0 * 86400.0 {
            self.tokens_7d.add(e);
        }
        if current - e.at <= 86400.0 {
            self.tokens_24h.add(e);
            let hours = (current / 3600.0).floor() as i64 - (e.at / 3600.0).floor() as i64;
            if (0..24).contains(&hours) {
                self.hourly_tokens[23 - hours as usize] += e.tokens[..4].iter().sum::<u64>();
            }
        }
        if current - e.at <= 18000.0 {
            self.tokens_5h.add(e);
        }
    }
    fn local_limits(&mut self, value: &Value, at: f64) {
        let plan = value["plan_type"].as_str().unwrap_or("");
        if (self.plan == "ChatGPT" || at >= self.quota_at) && !plan.is_empty() && plan != "unknown"
        {
            self.plan = format!("ChatGPT {}", plan.to_uppercase());
        }
        if at < self.quota_at {
            return;
        }
        self.quota_at = at;
        for (key, fallback, target) in [
            ("primary", 300, &mut self.primary_quota),
            ("secondary", 10080, &mut self.secondary_quota),
        ] {
            let minutes = value[key]["window_minutes"]
                .as_u64()
                .filter(|m| *m > 0)
                .unwrap_or(fallback);
            let label = if minutes >= 1440 {
                format!("{}d Weekly", minutes / 1440)
            } else if minutes >= 60 {
                format!("{}h Window", minutes / 60)
            } else {
                format!("{minutes}m Window")
            };
            *target = quota(&label, &value[key], "used_percent", "resets_at", minutes);
        }
    }
}
#[derive(Clone)]
struct Turn {
    at: f64,
    model: String,
    tokens: [u64; 5],
}
#[derive(Default)]
struct Log {
    inode: u64,
    device: u64,
    offset: u64,
    modified: Option<SystemTime>,
    model: String,
    seen: HashSet<String>,
    totals: [u64; 5],
    events: Vec<Turn>,
    limits: Option<(f64, Value)>,
}
impl Log {
    fn update(&mut self, path: &Path, claude: bool) -> std::io::Result<()> {
        let file = File::open(path)?;
        let meta = file.metadata()?;
        let modified = meta.modified().ok();
        if self.inode != meta.ino()
            || self.device != meta.dev()
            || meta.len() < self.offset
            || (meta.len() == self.offset && self.modified != modified)
        {
            *self = Self::default();
        }
        self.inode = meta.ino();
        self.device = meta.dev();
        self.modified = modified;
        if meta.len() == self.offset {
            return Ok(());
        }
        let mut reader = BufReader::new(file);
        reader.seek(SeekFrom::Start(self.offset))?;
        let mut line = Vec::new();
        loop {
            line.clear();
            if reader.read_until(b'\n', &mut line)? == 0 || !line.ends_with(b"\n") {
                break;
            }
            self.offset += line.len() as u64;
            let text = String::from_utf8_lossy(&line);
            if !(if claude {
                text.contains("\"usage\"")
            } else {
                text.contains("\"token_count\"") || text.contains("\"turn_context\"")
            }) {
                continue;
            }
            if let Ok(value) = serde_json::from_slice::<Value>(&line) {
                self.parse(&value, claude);
            }
        }
        Ok(())
    }
    fn parse(&mut self, v: &Value, claude: bool) {
        if claude {
            let Some(usage) = v["message"]["usage"].as_object() else {
                return;
            };
            let Some(at) = timestamp(&v["timestamp"]) else {
                return;
            };
            if let Some(id) = v["message"]["id"].as_str() {
                if !self.seen.insert(id.into()) {
                    return;
                }
            }
            let u = Value::Object(usage.clone());
            self.events.push(Turn {
                at,
                model: v["message"]["model"].as_str().unwrap_or("").into(),
                tokens: [
                    num(&u["input_tokens"]),
                    num(&u["cache_read_input_tokens"]),
                    num(&u["cache_creation_input_tokens"]),
                    num(&u["output_tokens"]),
                    num(&u["output_tokens_details"]["thinking_tokens"]),
                ],
            });
        } else {
            if v["type"] == "turn_context" {
                if let Some(model) = v["payload"]["model"].as_str() {
                    self.model = model.into();
                }
                return;
            }
            if v["payload"]["type"] != "token_count" {
                return;
            }
            let Some(at) = timestamp(&v["timestamp"]) else {
                return;
            };
            let payload = &v["payload"];
            if payload["rate_limits"].is_object()
                && (payload["rate_limits"]["primary"].is_object()
                    || payload["rate_limits"]["secondary"].is_object())
                && self.limits.as_ref().is_none_or(|(old, _)| at >= *old)
            {
                self.limits = Some((at, payload["rate_limits"].clone()));
            }
            let info = &payload["info"];
            let fields = [
                "input_tokens",
                "cached_input_tokens",
                "cache_write_input_tokens",
                "output_tokens",
                "reasoning_output_tokens",
            ];
            let mut tokens = [0; 5];
            if info["last_token_usage"].is_object() {
                for (i, field) in fields.iter().enumerate() {
                    tokens[i] = num(&info["last_token_usage"][field]);
                }
            } else if info["total_token_usage"].is_object() {
                for (i, field) in fields.iter().enumerate() {
                    tokens[i] =
                        num(&info["total_token_usage"][field]).saturating_sub(self.totals[i]);
                }
            } else {
                return;
            }
            if info["total_token_usage"].is_object() {
                for (i, field) in fields.iter().enumerate() {
                    self.totals[i] = num(&info["total_token_usage"][field]);
                }
            }
            tokens[0] = tokens[0].saturating_sub(tokens[1]);
            if tokens[..4].iter().sum::<u64>() > 0 {
                self.events.push(Turn {
                    at,
                    model: self.model.clone(),
                    tokens,
                });
            }
        }
    }
}
pub struct Collector {
    root: PathBuf,
    logs: HashMap<PathBuf, Log>,
}
impl Collector {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            logs: HashMap::new(),
        }
    }
    pub fn collect(&mut self, offline: bool) -> Vec<Provider> {
        let current = now();
        let mut providers = vec![Provider::new("claude"), Provider::new("codex")];
        let mut active = HashSet::new();
        for (index, directory) in [".claude/projects", ".codex/sessions"].iter().enumerate() {
            for entry in WalkDir::new(self.root.join(directory))
                .max_depth(if index == 0 { 2 } else { usize::MAX })
                .into_iter()
                .filter_map(Result::ok)
            {
                if !entry.file_type().is_file()
                    || entry.path().extension().is_none_or(|ext| ext != "jsonl")
                {
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let age = meta
                    .modified()
                    .ok()
                    .and_then(|t| SystemTime::now().duration_since(t).ok())
                    .unwrap_or_default();
                if age > Duration::from_secs(8 * 86400) {
                    continue;
                }
                let path = entry.path().to_path_buf();
                active.insert(path.clone());
                let log = self.logs.entry(path.clone()).or_default();
                if log.update(&path, index == 0).is_err() {
                    continue;
                }
                for event in &log.events {
                    providers[index].add(event, current);
                }
                if let Some((at, limits)) = &log.limits {
                    providers[index].local_limits(limits, *at);
                }
            }
        }
        self.logs.retain(|path, _| active.contains(path));
        let creds = read_json(&self.root.join(".claude/.credentials.json"));
        if let Some(plan) = creds["claudeAiOauth"]["subscriptionType"].as_str() {
            providers[0].plan = plan.to_uppercase();
        }
        for provider in &mut providers {
            if offline {
                provider.quota_note = "Local logs only".into();
            }
        }
        // Only the executable names are read; command arguments may contain credentials.
        if let Ok(entries) = fs::read_dir("/proc") {
            let uid = fs::metadata(&self.root)
                .map(|m| m.uid())
                .unwrap_or(u32::MAX);
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().parse::<u32>().is_err()
                    || entry.metadata().map(|m| m.uid() != uid).unwrap_or(true)
                {
                    continue;
                }
                if let Ok(cmd) = fs::read(entry.path().join("cmdline")) {
                    let mut names = cmd
                        .split(|b| *b == 0)
                        .take(2)
                        .filter_map(|b| std::str::from_utf8(b).ok())
                        .filter_map(|s| Path::new(s).file_name().and_then(|s| s.to_str()));
                    let name = names.next().unwrap_or("");
                    if name == "claude" || (name == "node" && names.next() == Some("claude")) {
                        providers[0].active_procs += 1;
                    }
                    if name == "codex" {
                        providers[1].active_procs += 1;
                    }
                }
            }
        }
        providers
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Api {
    pub data: Value,
    pub at: f64,
    pub error: String,
}
#[derive(Default, Deserialize, Serialize)]
struct ApiCache {
    api: Api,
    retry_at: f64,
    failures: u32,
}
struct ApiLock(PathBuf);
impl Drop for ApiLock {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}
fn load_api_cache(path: &Path) -> ApiCache {
    serde_json::from_value(read_json(path)).unwrap_or_default()
}
fn rate_limit_delay(header: Option<&str>, failures: u32, current: f64) -> f64 {
    let backoff = (300u64 * 2u64.pow(failures.saturating_sub(1).min(3))).min(1800) as f64;
    let requested = header
        .and_then(|value| {
            value.parse::<f64>().ok().or_else(|| {
                DateTime::parse_from_rfc2822(value)
                    .ok()
                    .map(|at| at.timestamp() as f64 - current)
            })
        })
        .filter(|value| value.is_finite())
        .unwrap_or(0.0);
    backoff.max(requested)
}
fn cached_api(path: &Path, fetch: impl FnOnce() -> Option<ureq::Response>) -> Api {
    let result = (|| -> std::io::Result<Api> {
        let directory = path.parent().expect("API cache directory");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)?;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
        let lock = path.with_extension("lock");
        let mut cached = load_api_cache(path);
        if cached.retry_at > now() {
            return Ok(cached.api);
        }
        let mut guard = None;
        for _ in 0..80 {
            match fs::create_dir(&lock) {
                Ok(()) => {
                    guard = Some(ApiLock(lock.clone()));
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let stale = fs::metadata(&lock)
                        .and_then(|meta| meta.modified())
                        .ok()
                        .and_then(|modified| modified.elapsed().ok())
                        .is_some_and(|age| age > Duration::from_secs(30));
                    if stale {
                        let _ = fs::remove_dir(&lock);
                    }
                    std::thread::sleep(Duration::from_millis(100));
                    cached = load_api_cache(path);
                    if cached.retry_at > now() {
                        return Ok(cached.api);
                    }
                }
                Err(error) => return Err(error),
            }
        }
        let Some(_guard) = guard else {
            cached.api.error = "Usage update in progress; retrying".into();
            return Ok(cached.api);
        };
        // Another monitor may have finished between our cache read and lock acquisition.
        cached = load_api_cache(path);
        if cached.retry_at > now() {
            return Ok(cached.api);
        }
        let current = now();
        cached.retry_at = current + 60.0;
        match fetch() {
            Some(response) if (200..300).contains(&response.status()) => {
                match response.into_json::<Value>() {
                    Ok(data)
                        if data["five_hour"].is_object()
                            || data["seven_day"].is_object()
                            || data["rate_limit"].is_object() =>
                    {
                        cached.api = Api {
                            data,
                            at: now(),
                            error: String::new(),
                        };
                        cached.failures = 0;
                    }
                    _ => cached.api.error = "Invalid usage API response".into(),
                }
            }
            Some(response) if response.status() == 429 => {
                cached.failures = cached.failures.saturating_add(1);
                cached.retry_at = current
                    + rate_limit_delay(response.header("Retry-After"), cached.failures, current);
                cached.api.error = "Rate limited (429)".into();
            }
            Some(response) => {
                let status = response.status();
                if status == 401 || status == 403 {
                    cached.api = Api::default();
                }
                cached.api.error = if status == 401 {
                    "Login expired; sign in through the CLI".into()
                } else {
                    format!("Usage API HTTP {status}")
                };
            }
            None => cached.api.error = "Usage API unreachable".into(),
        }
        if !cached.api.error.is_empty() {
            let retry = DateTime::<Utc>::from_timestamp(cached.retry_at as i64, 0)
                .map(|at| {
                    at.with_timezone(&chrono::FixedOffset::east_opt(9 * 3600).unwrap())
                        .format("%m/%d (%a) %H:%M KST")
                        .to_string()
                })
                .unwrap_or_default();
            cached.api.error = format!(
                "{}{} · retry {retry}",
                if cached.api.data.is_null() {
                    ""
                } else {
                    "Cached · "
                },
                cached.api.error
            );
        }
        use std::io::Write;
        let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
        let write = (|| -> std::io::Result<()> {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&temporary)?;
            file.write_all(&serde_json::to_vec(&cached)?)?;
            fs::rename(&temporary, path)
        })();
        if write.is_err() {
            let _ = fs::remove_file(&temporary);
            cached.api.error = format!("{} · Usage cache write failed", cached.api.error)
                .trim_start_matches(" · ")
                .into();
        }
        Ok(cached.api)
    })();
    result.unwrap_or_else(|_| {
        let mut api = load_api_cache(path).api;
        api.error = "Usage cache unavailable".into();
        api
    })
}
fn api_cache_path(root: &Path, provider: &str, account: &str) -> PathBuf {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    account.hash(&mut hash);
    root.join(".cache/usage-dashboard/api")
        .join(format!("{provider}-{:016x}.json", hash.finish()))
}
pub fn fetch_apis(root: &Path) -> Vec<Api> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(6))
        .build();
    let claude = read_json(&root.join(".claude/.credentials.json"));
    let codex = read_json(&root.join(".codex/auth.json"));
    [
        (
            "claude",
            "https://api.anthropic.com/api/oauth/usage",
            &claude["claudeAiOauth"]["accessToken"],
            claude["claudeAiOauth"]["accountUuid"].as_str(),
        ),
        (
            "codex",
            "https://chatgpt.com/backend-api/wham/usage",
            &codex["tokens"]["access_token"],
            codex["tokens"]["account_id"].as_str(),
        ),
    ]
    .into_iter()
    .map(|(provider, url, token, account)| {
        let Some(token) = token.as_str().filter(|value| !value.is_empty()) else {
            return Api {
                error: "Sign in through the CLI to see quota".into(),
                ..Api::default()
            };
        };
        let mut request = agent
            .get(url)
            .set("Authorization", &format!("Bearer {token}"))
            .set("Accept", "application/json");
        if provider == "claude" {
            request = request
                .set("anthropic-beta", "oauth-2025-04-20")
                .set("User-Agent", "claude-code/2.1");
        } else {
            request = request.set("User-Agent", "codex-cli/0.171");
            if let Some(account) = account {
                request = request.set("ChatGPT-Account-Id", account);
            }
        }
        cached_api(
            &api_cache_path(root, provider, account.unwrap_or(token)),
            || match request.call() {
                Ok(response) | Err(ureq::Error::Status(_, response)) => Some(response),
                Err(_) => None,
            },
        )
    })
    .collect()
}
pub fn apply_apis(providers: &mut [Provider], apis: &[Api]) {
    for (index, (p, api)) in providers.iter_mut().zip(apis).enumerate() {
        if api.data.is_null() {
            if !api.error.is_empty() {
                p.quota_note = api.error.clone();
            }
            continue;
        }
        if api.at < p.quota_at {
            continue;
        }
        p.quota_source = "api".into();
        p.quota_note = api.error.clone();
        if index == 0 {
            p.primary_quota = quota(
                "5h Window",
                &api.data["five_hour"],
                "utilization",
                "resets_at",
                300,
            );
            p.secondary_quota = quota(
                "7d Weekly",
                &api.data["seven_day"],
                "utilization",
                "resets_at",
                10080,
            );
            p.extra_quotas.clear();
            for (field, label) in [
                ("seven_day_opus", "7d Opus"),
                ("seven_day_sonnet", "7d Sonnet"),
                ("extra_usage", "Extra"),
            ] {
                if api.data[field]["utilization"].is_number() {
                    if let Some(q) =
                        quota(label, &api.data[field], "utilization", "resets_at", 10080)
                    {
                        p.extra_quotas.push(q);
                    }
                }
            }
        } else {
            if let Some(plan) = api.data["plan_type"].as_str() {
                p.plan = format!("ChatGPT {}", plan.to_uppercase());
            }
            let limits = &api.data["rate_limit"];
            p.primary_quota = quota(
                "5h Window",
                &limits["primary_window"],
                "used_percent",
                "reset_at",
                300,
            );
            p.secondary_quota = quota(
                "7d Weekly",
                &limits["secondary_window"],
                "used_percent",
                "reset_at",
                10080,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    struct TestCache(PathBuf);
    impl TestCache {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT: AtomicU64 = AtomicU64::new(0);
            Self(std::env::temp_dir().join(format!(
                "usage-api-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )))
        }
        fn path(&self) -> PathBuf {
            self.0.join("claude.json")
        }
        fn expire(&self) {
            let mut cached = load_api_cache(&self.path());
            cached.retry_at = 0.0;
            fs::write(self.path(), serde_json::to_vec(&cached).unwrap()).unwrap();
        }
    }
    impl Drop for TestCache {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn api_response(status: u16, headers: &str, body: &str) -> Option<ureq::Response> {
        let response: ureq::Response = format!("HTTP/1.1 {status} Test\r\n{headers}\r\n{body}")
            .parse()
            .unwrap();
        Some(response)
    }
    #[test]
    fn shared_cache_survives_restarts_errors_and_recovers() {
        let cache = TestCache::new();
        let initial = cached_api(&cache.path(), || {
            api_response(200, "", r#"{"five_hour":{"utilization":25}}"#)
        });
        assert_eq!(initial.data["five_hour"]["utilization"], 25);
        let restarted = cached_api(&cache.path(), || panic!("restart must reuse fresh cache"));
        assert_eq!(restarted.at, initial.at);
        assert_eq!(
            fs::metadata(cache.path()).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&cache.0).unwrap().permissions().mode() & 0o777,
            0o700
        );
        cache.expire();
        let before = now();
        let limited = cached_api(&cache.path(), || {
            api_response(429, "Retry-After: 0\r\n", "{}")
        });
        assert_eq!(limited.data, initial.data);
        assert!(limited.error.contains("Cached"));
        assert!(limited.error.contains("429"));
        assert!(limited.error.contains("KST"));
        let mut providers = vec![Provider::new("claude")];
        apply_apis(&mut providers, std::slice::from_ref(&limited));
        assert_eq!(
            providers[0].primary_quota.as_ref().unwrap().used_percent,
            Some(25.0)
        );
        assert!(providers[0].quota_note.contains("Cached"));
        assert!(load_api_cache(&cache.path()).retry_at >= before + 300.0);
        cached_api(&cache.path(), || {
            panic!("manual refresh must honor shared cooldown")
        });
        cache.expire();
        cached_api(&cache.path(), || api_response(429, "", "{}"));
        assert!(load_api_cache(&cache.path()).retry_at >= before + 600.0);
        cache.expire();
        let invalid = cached_api(&cache.path(), || api_response(200, "", "{}"));
        assert_eq!(invalid.data, initial.data);
        assert!(invalid.error.contains("Invalid"));
        cache.expire();
        let unreachable = cached_api(&cache.path(), || None);
        assert_eq!(unreachable.data, initial.data);
        assert!(unreachable.error.contains("unreachable"));
        cache.expire();
        let recovered = cached_api(&cache.path(), || {
            api_response(200, "", r#"{"five_hour":{"utilization":31}}"#)
        });
        assert_eq!(recovered.data["five_hour"]["utilization"], 31);
        assert!(recovered.error.is_empty());
        assert_eq!(load_api_cache(&cache.path()).failures, 0);
        cache.expire();
        let expired = cached_api(&cache.path(), || api_response(401, "", "{}"));
        assert!(expired.data.is_null());
        assert!(expired.error.contains("Login expired"));
        assert!(load_api_cache(&cache.path()).api.data.is_null());
    }
    #[test]
    fn simultaneous_monitors_make_one_request() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc, Barrier,
        };
        let cache = TestCache::new();
        let count = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(Barrier::new(4));
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let path = cache.path();
                let count = count.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    cached_api(&path, || {
                        count.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(150));
                        api_response(200, "", r#"{"five_hour":{"utilization":25}}"#)
                    })
                })
            })
            .collect();
        for thread in threads {
            assert_eq!(thread.join().unwrap().data["five_hour"]["utilization"], 25);
        }
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(!cache.path().with_extension("lock").exists());
    }
    #[test]
    fn retry_after_dates_and_account_isolation() {
        let current = 1796200000.0;
        assert_eq!(rate_limit_delay(Some("0"), 1, current), 300.0);
        assert_eq!(rate_limit_delay(Some("900"), 1, current), 900.0);
        assert_eq!(rate_limit_delay(Some("bad"), 20, current), 1800.0);
        let at = DateTime::<Utc>::from_timestamp(current as i64 + 1200, 0)
            .unwrap()
            .to_rfc2822();
        assert_eq!(rate_limit_delay(Some(&at), 1, current), 1200.0);
        assert_ne!(
            api_cache_path(Path::new("/tmp"), "claude", "account-a"),
            api_cache_path(Path::new("/tmp"), "claude", "account-b")
        );
        let cache = TestCache::new();
        fs::create_dir_all(&cache.0).unwrap();
        fs::write(cache.path(), "{partial").unwrap();
        let empty = cached_api(&cache.path(), || api_response(429, "", "{}"));
        assert!(empty.data.is_null());
        assert!(empty.error.contains("429"));
        assert!(!empty.error.contains("Cached"));
        cache.expire();
        let lock = cache.path().with_extension("lock");
        fs::create_dir(&lock).unwrap();
        File::open(&lock)
            .unwrap()
            .set_times(
                fs::FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(31)),
            )
            .unwrap();
        let recovered = cached_api(&cache.path(), || {
            api_response(200, "", r#"{"five_hour":{"utilization":10}}"#)
        });
        assert_eq!(recovered.data["five_hour"]["utilization"], 10);
        assert!(!lock.exists());
    }
    #[test]
    fn incremental_logs_handle_duplicates_partial_lines_and_truncation() {
        let path = std::env::temp_dir().join(format!("usage-log-test-{}", std::process::id()));
        let event = json!({"timestamp": "2026-12-02T00:00:00Z", "message": {"id":"a","model":"test","usage":{"input_tokens":100,"output_tokens":10}}});
        let line = format!("{event}\n");
        fs::write(&path, format!("{line}{line}{{\"timestamp\":")).unwrap();
        let mut log = Log::default();
        log.update(&path, true).unwrap();
        assert_eq!(log.events.len(), 1);
        assert_eq!(log.offset, (line.len() * 2) as u64);
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        use std::io::Write;
        writeln!(file, "null}}").unwrap();
        log.update(&path, true).unwrap();
        assert_eq!(log.events.len(), 1);
        fs::write(&path, line).unwrap();
        log.update(&path, true).unwrap();
        assert_eq!(log.events.len(), 1);
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn codex_totals_after_last_usage_only_add_the_delta() {
        let mut log = Log::default();
        let first = json!({"timestamp":"2026-12-02T00:00:00Z","payload":{"type":"token_count","info":{
            "last_token_usage":{"input_tokens":100,"cached_input_tokens":20,"output_tokens":10},
            "total_token_usage":{"input_tokens":100,"cached_input_tokens":20,"output_tokens":10}}}});
        log.parse(&first, false);
        let second = json!({"timestamp":"2026-12-02T00:00:01Z","payload":{"type":"token_count","info":{
            "total_token_usage":{"input_tokens":200,"cached_input_tokens":40,"output_tokens":20}}}});
        log.parse(&second, false);
        assert_eq!(log.events.len(), 2);
        assert_eq!(log.events[1].tokens, [80, 20, 0, 10, 0]);
    }
}
