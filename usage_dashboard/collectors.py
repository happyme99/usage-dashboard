"""Local session and quota collectors for Claude Code and Codex CLI."""

from __future__ import annotations

import glob
import json
import os
import subprocess
import threading
import time
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from datetime import datetime, timezone
from typing import Any, Dict, List, Optional, Tuple




def _short_tok(n: int) -> str:
    if n >= 1_000_000:
        return f"{n / 1_000_000:.2f}M"
    if n >= 1_000:
        return f"{n / 1_000:.1f}K"
    return str(n)


def _parse_iso(ts: Optional[str]) -> Optional[float]:
    if not ts:
        return None
    try:
        s = ts.strip()
        if s.endswith("Z"):
            s = s[:-1] + "+00:00"
        return datetime.fromisoformat(s).timestamp()
    except Exception:
        return None


def _safe_float(val: Any) -> Optional[float]:
    if val is None:
        return None
    try:
        return float(val)
    except (TypeError, ValueError):
        return None


def _safe_int(val: Any) -> int:
    if val is None:
        return 0
    try:
        return int(val)
    except (TypeError, ValueError):
        return 0


@dataclass
class QuotaWindow:
    label: str
    used_percent: Optional[float] = None  # 0.0 - 100.0
    resets_at: Optional[float] = None     # unix timestamp
    window_minutes: Optional[int] = None


@dataclass
class TokenBucket:
    input_tokens: int = 0
    cached_tokens: int = 0
    cache_write_tokens: int = 0
    output_tokens: int = 0
    reasoning_tokens: int = 0
    turns: int = 0

    @property
    def total_tokens(self) -> int:
        return (
            self.input_tokens
            + self.cached_tokens
            + self.cache_write_tokens
            + self.output_tokens
        )

    @property
    def cache_hit_ratio(self) -> Optional[float]:
        denom = self.input_tokens + self.cached_tokens + self.cache_write_tokens
        if denom <= 0:
            return None
        return (self.cached_tokens / denom) * 100.0


@dataclass
class SessionInfo:
    provider: str
    session_id: str
    model: str
    last_active: float
    turns: int
    tokens: int
    cwd: str = ""


@dataclass
class ProviderSnapshot:
    name: str
    key: str  # "claude" | "codex"
    installed: bool = True
    plan: str = ""
    active_procs: int = 0
    last_active: Optional[float] = None
    active_model: str = ""
    models_used: Dict[str, int] = field(default_factory=dict)

    # Quota windows (primary = 5h, secondary = 7d, extra = optional)
    primary_quota: Optional[QuotaWindow] = None
    secondary_quota: Optional[QuotaWindow] = None
    extra_quotas: List[QuotaWindow] = field(default_factory=list)
    quota_source: str = "none"   # "api" | "local" | "unsupported" | "error"
    quota_note: str = ""
    quota_updated_at: Optional[float] = None

    # Token usage by window
    tokens_5h: TokenBucket = field(default_factory=TokenBucket)
    tokens_24h: TokenBucket = field(default_factory=TokenBucket)
    tokens_7d: TokenBucket = field(default_factory=TokenBucket)

    # Hourly activity over last 24h (index 0 = 23h ago, index 23 = current hour)
    hourly_tokens: List[int] = field(default_factory=lambda: [0] * 24)
    recent_sessions: List[SessionInfo] = field(default_factory=list)

    def to_dict(self) -> Dict[str, Any]:
        def qdict(q: Optional[QuotaWindow]) -> Optional[Dict[str, Any]]:
            if not q:
                return None
            return {
                "label": q.label,
                "used_percent": q.used_percent,
                "resets_at": q.resets_at,
                "window_minutes": q.window_minutes,
            }

        def bdict(b: TokenBucket) -> Dict[str, Any]:
            return {
                "input": b.input_tokens,
                "cached": b.cached_tokens,
                "cache_write": b.cache_write_tokens,
                "output": b.output_tokens,
                "reasoning": b.reasoning_tokens,
                "total": b.total_tokens,
                "turns": b.turns,
                "cache_hit_pct": round(b.cache_hit_ratio, 1) if b.cache_hit_ratio is not None else None,
            }

        return {
            "name": self.name,
            "key": self.key,
            "plan": self.plan,
            "active_procs": self.active_procs,
            "last_active": self.last_active,
            "active_model": self.active_model,
            "quota_source": self.quota_source,
            "quota_note": self.quota_note,
            "primary_quota": qdict(self.primary_quota),
            "secondary_quota": qdict(self.secondary_quota),
            "extra_quotas": [qdict(q) for q in self.extra_quotas],
            "tokens_5h": bdict(self.tokens_5h),
            "tokens_24h": bdict(self.tokens_24h),
            "tokens_7d": bdict(self.tokens_7d),
            "hourly_tokens": self.hourly_tokens,
        }


# ---------------------------------------------------------------------------
# Process detection
# ---------------------------------------------------------------------------

def detect_running_procs() -> Dict[str, int]:
    """Count running Claude and Codex CLI processes for the current user."""
    counts = {"claude": 0, "codex": 0}
    try:
        out = subprocess.check_output(
            ["ps", "-u", str(os.getuid()), "-o", "pid,args"],
            text=True,
            stderr=subprocess.DEVNULL,
            timeout=1.5,
        )
        my_pid = str(os.getpid())
        for line in out.splitlines()[1:]:
            parts = line.strip().split(None, 1)
            if len(parts) < 2:
                continue
            pid, cmd = parts
            if pid == my_pid or "ai-pulse" in cmd or "ai_pulse" in cmd:
                continue
            tokens = cmd.split()
            if not tokens:
                continue
            exe = os.path.basename(tokens[0])
            if exe == "usage":
                continue
            # Handle node-wrapped claude or direct binaries
            if exe == "claude" or (exe == "node" and len(tokens) > 1 and os.path.basename(tokens[1]) == "claude"):
                counts["claude"] += 1
            elif exe == "codex":
                counts["codex"] += 1
    except Exception:
        pass
    return counts


# ---------------------------------------------------------------------------
# File parse cache (keyed by path -> (mtime, size, parsed_events))
# ---------------------------------------------------------------------------

@dataclass
class _TurnEvent:
    ts: float
    model: str
    inp: int
    cached: int
    cache_write: int
    out: int
    reasoning: int = 0


class _FileCache:
    def __init__(self) -> None:
        self._cache: Dict[str, Tuple[float, int, Any]] = {}

    def get(self, path: str) -> Optional[Any]:
        try:
            st = os.stat(path)
        except OSError:
            return None
        entry = self._cache.get(path)
        if entry and entry[0] == st.st_mtime and entry[1] == st.st_size:
            return entry[2]
        return None

    def set(self, path: str, value: Any) -> None:
        try:
            st = os.stat(path)
            self._cache[path] = (st.st_mtime, st.st_size, value)
        except OSError:
            pass


# ---------------------------------------------------------------------------
# Helpers to aggregate turn events into windows + hourly buckets
# ---------------------------------------------------------------------------

def _aggregate_events(
    snap: ProviderSnapshot,
    events: List[_TurnEvent],
    now: float,
) -> None:
    t5 = now - 5 * 3600
    t24 = now - 24 * 3600
    t7 = now - 7 * 86400

    cur_hour_start = int(now // 3600) * 3600
    hourly = [0] * 24

    latest_ts = snap.last_active or 0.0
    latest_model = snap.active_model

    for ev in events:
        if ev.ts > latest_ts:
            latest_ts = ev.ts
            if ev.model:
                latest_model = ev.model

        if ev.ts >= t7:
            _add_bucket(snap.tokens_7d, ev)
            if ev.model:
                snap.models_used[ev.model] = snap.models_used.get(ev.model, 0) + 1
        if ev.ts >= t24:
            _add_bucket(snap.tokens_24h, ev)
            hours_ago = int((cur_hour_start - int(ev.ts // 3600) * 3600) // 3600)
            if 0 <= hours_ago < 24:
                hourly[23 - hours_ago] += ev.inp + ev.cached + ev.cache_write + ev.out
        if ev.ts >= t5:
            _add_bucket(snap.tokens_5h, ev)

    snap.hourly_tokens = hourly
    if latest_ts > 0:
        snap.last_active = latest_ts
    if latest_model:
        snap.active_model = latest_model


def _add_bucket(b: TokenBucket, ev: _TurnEvent) -> None:
    b.input_tokens += ev.inp
    b.cached_tokens += ev.cached
    b.cache_write_tokens += ev.cache_write
    b.output_tokens += ev.out
    b.reasoning_tokens += ev.reasoning
    b.turns += 1


# ---------------------------------------------------------------------------
# Claude Collector
# ---------------------------------------------------------------------------

class ClaudeCollector:
    CREDS_PATH = os.path.expanduser("~/.claude/.credentials.json")
    PROJECTS_GLOB = os.path.expanduser("~/.claude/projects/*/*.jsonl")
    USAGE_URL = "https://api.anthropic.com/api/oauth/usage"

    def __init__(self) -> None:
        self._cache = _FileCache()
        self._api_lock = threading.Lock()
        self._api_data: Optional[Dict[str, Any]] = None
        self._api_error: str = ""
        self._api_fetched_at: float = 0.0
        self._api_fetching: bool = False

    def _read_creds(self) -> Dict[str, Any]:
        try:
            with open(self.CREDS_PATH, "r", encoding="utf-8") as f:
                data = json.load(f)
            return data.get("claudeAiOauth", {}) if isinstance(data, dict) else {}
        except Exception:
            return {}

    def _fetch_api_sync(self) -> None:
        creds = self._read_creds()
        token = creds.get("accessToken")
        if not token:
            with self._api_lock:
                self._api_error = "No OAuth token in ~/.claude/.credentials.json"
                self._api_fetched_at = time.time()
                self._api_fetching = False
            return

        req = urllib.request.Request(
            self.USAGE_URL,
            headers={
                "Authorization": f"Bearer {token}",
                "anthropic-beta": "oauth-2025-04-20",
                "Accept": "application/json",
                "User-Agent": "claude-code/2.1",
            },
            method="GET",
        )
        try:
            with urllib.request.urlopen(req, timeout=6) as resp:
                body = json.loads(resp.read().decode("utf-8"))
            with self._api_lock:
                self._api_data = body
                self._api_error = ""
                self._api_fetched_at = time.time()
        except urllib.error.HTTPError as e:
            msg = f"HTTP {e.code}"
            if e.code == 401:
                msg = "OAuth token expired (run claude to refresh)"
            elif e.code == 429:
                msg = "Usage API rate-limited (cached)"
            with self._api_lock:
                self._api_error = msg
                self._api_fetched_at = time.time()
        except Exception as e:
            with self._api_lock:
                self._api_error = f"Offline/net: {type(e).__name__}"
                self._api_fetched_at = time.time()
        finally:
            with self._api_lock:
                self._api_fetching = False

    def trigger_api_refresh(self, force: bool = False, api_interval: float = 60.0, block: bool = False) -> None:
        now = time.time()
        with self._api_lock:
            if self._api_fetching:
                return
            if not force and (now - self._api_fetched_at) < api_interval:
                return
            self._api_fetching = True
        if block:
            self._fetch_api_sync()
        else:
            t = threading.Thread(target=self._fetch_api_sync, daemon=True)
            t.start()

    def _parse_session_file(self, path: str) -> Tuple[List[_TurnEvent], Optional[SessionInfo]]:
        cached = self._cache.get(path)
        if cached is not None:
            return cached

        events: List[_TurnEvent] = []
        seen_ids: set[str] = set()
        last_ts = 0.0
        last_model = ""
        total_tok = 0
        cwd = ""

        try:
            with open(path, "r", encoding="utf-8", errors="ignore") as f:
                for line in f:
                    if '"usage"' not in line:
                        continue
                    try:
                        d = json.loads(line)
                    except Exception:
                        continue
                    if not cwd and isinstance(d.get("cwd"), str):
                        cwd = d["cwd"]
                    msg = d.get("message")
                    if not isinstance(msg, dict) or "usage" not in msg:
                        continue
                    msg_id = msg.get("id")
                    if msg_id and msg_id in seen_ids:
                        continue
                    if msg_id:
                        seen_ids.add(msg_id)
                    ts = _parse_iso(d.get("timestamp"))
                    if ts is None:
                        continue
                    u = msg["usage"]
                    model = str(msg.get("model") or "")
                    inp = _safe_int(u.get("input_tokens"))
                    cached_in = _safe_int(u.get("cache_read_input_tokens"))
                    cache_wr = _safe_int(u.get("cache_creation_input_tokens"))
                    out = _safe_int(u.get("output_tokens"))
                    reasoning = _safe_int((u.get("output_tokens_details") or {}).get("thinking_tokens"))
                    events.append(_TurnEvent(ts, model, inp, cached_in, cache_wr, out, reasoning))
                    total_tok += inp + cached_in + cache_wr + out
                    if ts > last_ts:
                        last_ts = ts
                        if model:
                            last_model = model
        except OSError:
            pass

        sess: Optional[SessionInfo] = None
        if events:
            sid = os.path.splitext(os.path.basename(path))[0][:12]
            if not cwd:
                parent = os.path.basename(os.path.dirname(path))
                cwd = parent.replace("-", "/")
            sess = SessionInfo(
                provider="claude",
                session_id=sid,
                model=last_model or "claude",
                last_active=last_ts,
                turns=len(events),
                tokens=total_tok,
                cwd=cwd,
            )

        res = (events, sess)
        self._cache.set(path, res)
        return res

    def collect(self, now: float, offline: bool = False, active_procs: int = 0, block_api: bool = False) -> ProviderSnapshot:
        snap = ProviderSnapshot(name="Claude Code", key="claude", active_procs=active_procs)
        creds = self._read_creds()
        sub = creds.get("subscriptionType", "")
        tier = creds.get("rateLimitTier", "")
        if sub:
            tier_short = tier.replace("default_claude_", "").replace("_", " ").strip() if tier else ""
            if tier_short.lower() in ("", "ai", sub.lower()):
                snap.plan = sub.upper()
            else:
                snap.plan = f"{sub.upper()} · {tier_short}"

        if not offline:
            self.trigger_api_refresh(force=block_api, block=block_api)

        with self._api_lock:
            api_data = self._api_data
            api_err = self._api_error
            fetched_at = self._api_fetched_at

        if api_data and isinstance(api_data, dict):
            snap.quota_source = "api"
            snap.quota_updated_at = fetched_at
            five = api_data.get("five_hour")
            if isinstance(five, dict):
                snap.primary_quota = QuotaWindow(
                    label="5h Window",
                    used_percent=_safe_float(five.get("utilization")),
                    resets_at=_parse_iso(five.get("resets_at")),
                    window_minutes=300,
                )
            seven = api_data.get("seven_day")
            if isinstance(seven, dict):
                snap.secondary_quota = QuotaWindow(
                    label="7d Weekly",
                    used_percent=_safe_float(seven.get("utilization")),
                    resets_at=_parse_iso(seven.get("resets_at")),
                    window_minutes=10080,
                )
            for k, lbl in [
                ("seven_day_opus", "7d Opus"),
                ("seven_day_sonnet", "7d Sonnet"),
                ("extra_usage", "Extra"),
            ]:
                sub_q = api_data.get(k)
                if isinstance(sub_q, dict) and sub_q.get("utilization") is not None:
                    snap.extra_quotas.append(
                        QuotaWindow(
                            label=lbl,
                            used_percent=_safe_float(sub_q.get("utilization")),
                            resets_at=_parse_iso(sub_q.get("resets_at")),
                        )
                    )
            if api_err:
                snap.quota_note = api_err
        elif offline:
            snap.quota_source = "local"
            snap.quota_note = "Offline mode (press [o] for live API)"
        else:
            snap.quota_source = "error" if api_err else "local"
            snap.quota_note = api_err or "Fetching OAuth usage..."

        # Scan local JSONL sessions (only files modified within last 8 days)
        cutoff = now - 8 * 86400
        all_events: List[_TurnEvent] = []
        sessions: List[SessionInfo] = []
        for path in glob.glob(self.PROJECTS_GLOB):
            try:
                if os.path.getmtime(path) < cutoff:
                    continue
            except OSError:
                continue
            evs, sess = self._parse_session_file(path)
            all_events.extend(evs)
            if sess:
                sessions.append(sess)

        _aggregate_events(snap, all_events, now)
        sessions.sort(key=lambda s: s.last_active, reverse=True)
        snap.recent_sessions = sessions[:8]
        return snap


# ---------------------------------------------------------------------------
# Codex Collector
# ---------------------------------------------------------------------------

class CodexCollector:
    AUTH_PATH = os.path.expanduser("~/.codex/auth.json")
    SESSIONS_GLOB = os.path.expanduser("~/.codex/sessions/**/*.jsonl")
    USAGE_URL = "https://chatgpt.com/backend-api/wham/usage"

    def __init__(self) -> None:
        self._cache = _FileCache()
        self._api_lock = threading.Lock()
        self._api_data: Optional[Dict[str, Any]] = None
        self._api_error: str = ""
        self._api_fetched_at: float = 0.0
        self._api_fetching: bool = False

    def _read_auth(self) -> Dict[str, Any]:
        try:
            with open(self.AUTH_PATH, "r", encoding="utf-8") as f:
                return json.load(f)
        except Exception:
            return {}

    def _fetch_api_sync(self) -> None:
        auth = self._read_auth()
        tokens = auth.get("tokens") or {}
        access_token = tokens.get("access_token")
        account_id = tokens.get("account_id")
        if not access_token:
            with self._api_lock:
                self._api_fetched_at = time.time()
                self._api_fetching = False
            return

        headers = {
            "Authorization": f"Bearer {access_token}",
            "Accept": "application/json",
            "User-Agent": "codex-cli/0.171",
        }
        if account_id:
            headers["ChatGPT-Account-Id"] = account_id

        req = urllib.request.Request(self.USAGE_URL, headers=headers, method="GET")
        try:
            with urllib.request.urlopen(req, timeout=6) as resp:
                body = json.loads(resp.read().decode("utf-8"))
            with self._api_lock:
                self._api_data = body
                self._api_error = ""
                self._api_fetched_at = time.time()
        except Exception as e:
            with self._api_lock:
                self._api_error = f"{type(e).__name__}"
                self._api_fetched_at = time.time()
        finally:
            with self._api_lock:
                self._api_fetching = False

    def trigger_api_refresh(self, force: bool = False, api_interval: float = 60.0, block: bool = False) -> None:
        now = time.time()
        with self._api_lock:
            if self._api_fetching:
                return
            if not force and (now - self._api_fetched_at) < api_interval:
                return
            self._api_fetching = True
        if block:
            self._fetch_api_sync()
        else:
            t = threading.Thread(target=self._fetch_api_sync, daemon=True)
            t.start()

    def _parse_session_file(
        self, path: str
    ) -> Tuple[List[_TurnEvent], Optional[SessionInfo], Optional[Tuple[float, Dict[str, Any]]]]:
        cached = self._cache.get(path)
        if cached is not None:
            return cached

        events: List[_TurnEvent] = []
        last_rate_limits: Optional[Tuple[float, Dict[str, Any]]] = None
        last_ts = 0.0
        model = ""
        cwd = ""
        sid = os.path.splitext(os.path.basename(path))[0][-12:]
        prev_totals = (0, 0, 0, 0, 0)

        try:
            with open(path, "r", encoding="utf-8", errors="ignore") as f:
                for line in f:
                    if not (
                        '"token_count"' in line
                        or '"session_meta"' in line
                        or '"turn_context"' in line
                    ):
                        continue
                    try:
                        d = json.loads(line)
                    except Exception:
                        continue
                    etype = d.get("type")
                    p = d.get("payload")
                    if not isinstance(p, dict):
                        continue
                    if etype == "session_meta":
                        if p.get("cwd"):
                            cwd = str(p["cwd"])
                        if p.get("id"):
                            sid = str(p["id"])[:12]
                        continue
                    if etype == "turn_context":
                        if p.get("model"):
                            model = str(p["model"])
                        continue
                    if p.get("type") == "token_count":
                        ts = _parse_iso(d.get("timestamp"))
                        if ts is None:
                            continue
                        rl = p.get("rate_limits")
                        if isinstance(rl, dict) and (rl.get("primary") or rl.get("secondary")):
                            if last_rate_limits is None or ts >= last_rate_limits[0]:
                                last_rate_limits = (ts, rl)

                        info = p.get("info")
                        if isinstance(info, dict):
                            last_u = info.get("last_token_usage")
                            tot_u = info.get("total_token_usage")
                            if isinstance(last_u, dict):
                                inp = _safe_int(last_u.get("input_tokens"))
                                cached_in = _safe_int(last_u.get("cached_input_tokens"))
                                cache_wr = _safe_int(last_u.get("cache_write_input_tokens"))
                                out = _safe_int(last_u.get("output_tokens"))
                                reas = _safe_int(last_u.get("reasoning_output_tokens"))
                                # Note: in Codex, input_tokens includes cached_input_tokens
                                non_cached_in = max(0, inp - cached_in)
                                if (non_cached_in + cached_in + out) > 0:
                                    events.append(_TurnEvent(ts, model or "codex", non_cached_in, cached_in, cache_wr, out, reas))
                                    if ts > last_ts:
                                        last_ts = ts
                            elif isinstance(tot_u, dict):
                                cur = (
                                    _safe_int(tot_u.get("input_tokens")),
                                    _safe_int(tot_u.get("cached_input_tokens")),
                                    _safe_int(tot_u.get("cache_write_input_tokens")),
                                    _safe_int(tot_u.get("output_tokens")),
                                    _safe_int(tot_u.get("reasoning_output_tokens")),
                                )
                                diff = tuple(max(0, c - pr) for c, pr in zip(cur, prev_totals))
                                prev_totals = cur
                                non_cached = max(0, diff[0] - diff[1])
                                if (non_cached + diff[1] + diff[3]) > 0:
                                    events.append(_TurnEvent(ts, model or "codex", non_cached, diff[1], diff[2], diff[3], diff[4]))
                                    if ts > last_ts:
                                        last_ts = ts
        except OSError:
            pass

        sess: Optional[SessionInfo] = None
        if events:
            tot = sum(e.inp + e.cached + e.cache_write + e.out for e in events)
            sess = SessionInfo(
                provider="codex",
                session_id=sid,
                model=model or "codex",
                last_active=last_ts,
                turns=len(events),
                tokens=tot,
                cwd=cwd,
            )

        res = (events, sess, last_rate_limits)
        self._cache.set(path, res)
        return res

    def collect(self, now: float, offline: bool = False, active_procs: int = 0, block_api: bool = False) -> ProviderSnapshot:
        snap = ProviderSnapshot(name="Codex CLI", key="codex", active_procs=active_procs)

        cutoff = now - 8 * 86400
        all_events: List[_TurnEvent] = []
        sessions: List[SessionInfo] = []
        best_rl: Optional[Tuple[float, Dict[str, Any]]] = None
        known_plan: str = ""

        for path in glob.glob(self.SESSIONS_GLOB, recursive=True):
            try:
                if os.path.getmtime(path) < cutoff:
                    continue
            except OSError:
                continue
            evs, sess, rl = self._parse_session_file(path)
            all_events.extend(evs)
            if sess:
                sessions.append(sess)
            if rl:
                pt = str(rl[1].get("plan_type") or "").strip()
                if pt and pt.lower() != "unknown":
                    known_plan = pt
                if best_rl is None or rl[0] > best_rl[0]:
                    best_rl = rl

        _aggregate_events(snap, all_events, now)
        sessions.sort(key=lambda s: s.last_active, reverse=True)
        snap.recent_sessions = sessions[:8]

        # Populate rate_limits from latest local session JSONL first
        if best_rl:
            rl_ts, rl = best_rl
            snap.quota_source = "local"
            snap.quota_updated_at = rl_ts
            plan = str(rl.get("plan_type") or "").strip()
            if plan.lower() == "unknown":
                plan = known_plan
            snap.plan = f"ChatGPT {plan.upper()}" if plan else "ChatGPT"
            prim = rl.get("primary")
            if isinstance(prim, dict):
                wm = _safe_int(prim.get("window_minutes")) or 300
                snap.primary_quota = QuotaWindow(
                    label=f"{wm // 60}h Window" if wm >= 60 else f"{wm}m Window",
                    used_percent=_safe_float(prim.get("used_percent")),
                    resets_at=_safe_float(prim.get("resets_at")),
                    window_minutes=wm,
                )
            sec = rl.get("secondary")
            if isinstance(sec, dict):
                wm = _safe_int(sec.get("window_minutes")) or 10080
                lbl = f"{wm // 1440}d Weekly" if wm >= 1440 else f"{wm // 60}h Window"
                snap.secondary_quota = QuotaWindow(
                    label=lbl,
                    used_percent=_safe_float(sec.get("used_percent")),
                    resets_at=_safe_float(sec.get("resets_at")),
                    window_minutes=wm,
                )

        # If online & (no local rl or local rl is older than 2 min), also poll wham/usage
        if not offline and (best_rl is None or (now - best_rl[0]) > 120):
            self.trigger_api_refresh(force=block_api, block=block_api)

        with self._api_lock:
            api_data = self._api_data
            fetched_at = self._api_fetched_at

        if api_data and isinstance(api_data, dict):
            rl_api = api_data.get("rate_limit") or {}
            if isinstance(rl_api, dict) and (rl_api.get("primary_window") or rl_api.get("secondary_window")):
                if best_rl is None or fetched_at > best_rl[0]:
                    snap.quota_source = "api"
                    snap.quota_updated_at = fetched_at
                    if api_data.get("plan_type"):
                        snap.plan = f"ChatGPT {str(api_data['plan_type']).upper()}"
                    pw = rl_api.get("primary_window")
                    if isinstance(pw, dict):
                        snap.primary_quota = QuotaWindow(
                            label="5h Window",
                            used_percent=_safe_float(pw.get("used_percent")),
                            resets_at=_safe_float(pw.get("reset_at")),
                            window_minutes=_safe_int(pw.get("limit_window_seconds")) // 60 or 300,
                        )
                    sw = rl_api.get("secondary_window")
                    if isinstance(sw, dict):
                        snap.secondary_quota = QuotaWindow(
                            label="7d Weekly",
                            used_percent=_safe_float(sw.get("used_percent")),
                            resets_at=_safe_float(sw.get("reset_at")),
                            window_minutes=_safe_int(sw.get("limit_window_seconds")) // 60 or 10080,
                        )

        return snap
