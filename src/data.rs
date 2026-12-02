use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, Seek, SeekFrom},
    os::unix::fs::MetadataExt,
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

#[derive(Clone, Default)]
pub struct Api {
    pub data: Value,
    pub at: f64,
    pub error: String,
}
pub fn retain_api(apis: &mut Vec<Api>, values: Vec<Api>) {
    for (index, value) in values.into_iter().enumerate() {
        if apis.len() <= index {
            apis.push(value);
        } else if value.data.is_null() {
            apis[index].error = value.error;
        } else {
            apis[index] = value;
        }
    }
}
pub fn fetch_apis(root: &Path) -> Vec<Api> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(6))
        .build();
    let claude = read_json(&root.join(".claude/.credentials.json"));
    let codex = read_json(&root.join(".codex/auth.json"));
    [
        (
            "https://api.anthropic.com/api/oauth/usage",
            &claude["claudeAiOauth"]["accessToken"],
            None,
        ),
        (
            "https://chatgpt.com/backend-api/wham/usage",
            &codex["tokens"]["access_token"],
            codex["tokens"]["account_id"].as_str(),
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (url, token, account))| {
        let Some(token) = token.as_str() else {
            return Api {
                error: "Sign in through the CLI to see quota".into(),
                ..Api::default()
            };
        };
        let mut request = agent
            .get(url)
            .set("Authorization", &format!("Bearer {token}"))
            .set("Accept", "application/json");
        if i == 0 {
            request = request
                .set("anthropic-beta", "oauth-2025-04-20")
                .set("User-Agent", "claude-code/2.1");
        }
        if i == 1 {
            request = request.set("User-Agent", "codex-cli/0.171");
        }
        if let Some(account) = account {
            request = request.set("ChatGPT-Account-Id", account);
        }
        match request
            .call()
            .map_err(|error| match error {
                ureq::Error::Status(status, _) => format!("Usage API HTTP {status}"),
                _ => "Usage API unreachable".to_string(),
            })
            .and_then(|response| {
                response
                    .into_json::<Value>()
                    .map_err(|_| "Invalid usage API response".to_string())
            }) {
            Ok(data) => Api {
                data,
                at: now(),
                error: String::new(),
            },
            Err(error) => Api {
                error,
                ..Api::default()
            },
        }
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
    #[test]
    fn api_errors_keep_last_success_until_recovery() {
        let mut apis = vec![];
        retain_api(
            &mut apis,
            vec![Api {
                data: json!({"used": 10}),
                at: 1.0,
                ..Api::default()
            }],
        );
        retain_api(
            &mut apis,
            vec![Api {
                error: "unreachable".into(),
                ..Api::default()
            }],
        );
        assert_eq!(apis[0].data, json!({"used": 10}));
        assert_eq!(apis[0].at, 1.0);
        assert_eq!(apis[0].error, "unreachable");
        retain_api(
            &mut apis,
            vec![Api {
                data: json!({"used": 20}),
                at: 2.0,
                ..Api::default()
            }],
        );
        assert_eq!(apis[0].data, json!({"used": 20}));
        assert_eq!(apis[0].at, 2.0);
        assert!(apis[0].error.is_empty());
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
