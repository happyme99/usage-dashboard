"""Show Claude Code, Codex, and NVIDIA GPU usage in one terminal."""
from __future__ import annotations

import argparse
import json
import math
import os
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime
import select
import shutil
import subprocess
import sys
import termios
import time
import tty
from zoneinfo import ZoneInfo

from rich import box
from rich.console import Console, Group
from rich.live import Live
from rich.panel import Panel
from rich.segment import Segments
from rich.table import Table
from rich.text import Text

from .collectors import ClaudeCollector, CodexCollector, detect_running_procs
from .formatting import fmt_countdown, fmt_tokens

WINDOWS = ("5h", "24h", "7d")
KST = ZoneInfo("Asia/Seoul")
MUTED = "#939fb2"
EDGE = "#364152"
SURFACE = "#161c26"
TEXT = "#e4eaf3"
PANEL_STYLE = f"{TEXT} on {SURFACE}"
CLAUDE = "#f4a789"
CODEX = "#a8beff"
GPU = "#67ddc1"


def meter(percent, accent, width):
    filled = 0 if percent is None or not math.isfinite(percent) else round(max(0, min(100, percent)) * width / 100)
    return Text("━" * filled, style=accent, no_wrap=True).append("─" * (width - filled), EDGE)


def percent_text(value, decimals=0):
    return "—" if value is None or not math.isfinite(value) else f"{value:.{decimals}f}%"


def collect_ai(claude, codex, offline, block_api=False):
    now = time.time()
    processes = detect_running_procs()
    return [
        claude.collect(now, offline=offline, active_procs=processes["claude"], block_api=block_api),
        codex.collect(now, offline=offline, active_procs=processes["codex"], block_api=block_api),
    ]


def collect_gpu():
    executable = shutil.which("gpustat")
    if executable is None:
        return None, "gpustat executable unavailable"
    try:
        completed = subprocess.run([executable, "--json"], capture_output=True, text=True, check=True, timeout=6)
        data = json.loads(completed.stdout)
        if not isinstance(data, dict) or not isinstance(data.get("gpus"), list):
            raise ValueError
        for gpu in data["gpus"]:
            processes = gpu.pop("processes", None)
            gpu["users"] = Counter(process.get("username") or "?" for process in processes) if processes is not None else None
        return data, ""
    except FileNotFoundError:
        return None, "gpustat executable unavailable"
    except subprocess.TimeoutExpired:
        return None, "gpustat timed out"
    except (OSError, subprocess.CalledProcessError) as exc:
        return None, f"gpustat failed ({getattr(exc, 'returncode', None) or type(exc).__name__})"
    except (AttributeError, TypeError, ValueError):
        return None, "gpustat returned invalid JSON"


def provider_panel(snap, name, accent, window, remaining, offline, now, width, height):
    title = Text(name, style=f"bold {accent}")
    padding = 2 if width >= 50 else 1
    inner = width - 2 - 2 * padding
    if snap is None:
        return Panel(Text("Reading usage…", style=MUTED), title=title, title_align="left",
                     border_style=EDGE, style=PANEL_STYLE, height=height, padding=(0, padding))

    details = Text(" · ".join(filter(None, (snap.plan, snap.active_model))) or "No recent activity", style=MUTED,
                   no_wrap=True, overflow="ellipsis")
    quotas = []
    for quota in (snap.primary_quota, snap.secondary_quota, *snap.extra_quotas):
        if quota is None:
            continue
        used = quota.used_percent
        displayed = max(0, 100 - used) if remaining and used is not None and math.isfinite(used) else used
        color = "#ff8292" if used is not None and used >= 90 else "#ffd184" if used is not None and used >= 70 else accent
        reset_at = quota.resets_at
        if reset_at is not None and not math.isfinite(reset_at):
            reset_at = None
        value = percent_text(displayed, 1)
        summary = Text(quota.label, no_wrap=True)
        summary.append(" " * max(1, inner - len(quota.label) - len(value)))
        summary.append(value, f"bold {color}")
        countdown = fmt_countdown(reset_at, now, used)
        reset = Text(style=MUTED, no_wrap=True, overflow="ellipsis")
        if reset_at is not None:
            reset.append(f"{datetime.fromtimestamp(reset_at, KST):%m/%d %H:%M} KST")
            reset.append(f" · {countdown}" if countdown != "resetting..." else " · due")
        else:
            reset.append("Reset time unavailable")

        if quotas:
            quotas.append(Text())
        quotas.extend((summary, meter(displayed, color, inner), reset))

    bucket = getattr(snap, f"tokens_{window}")
    activity = Text(f"{window} tokens  ", style=MUTED, no_wrap=True, overflow="ellipsis")
    activity.append(fmt_tokens(bucket.total_tokens), style=f"bold {accent}")
    activity.append(f"  ·  {bucket.turns:,} turns", style=MUTED)
    source = "Usage API" if snap.quota_source == "api" else "Session logs"
    note = ("Local logs only" if offline else snap.quota_note) or (source if quotas else "Quota unavailable")
    if snap.active_procs:
        note += f" · {snap.active_procs} active"
    lines = [details, Text(), *quotas]
    gap = max(1, height - 3 - len(lines)) if height else 1
    lines.extend([Text()] * gap)
    lines.append(activity)
    return Panel(Group(*lines), title=title, title_align="left", subtitle=Text(note, style=MUTED),
                 subtitle_align="left", border_style=EDGE, style=PANEL_STYLE,
                 height=height, padding=(0, padding))


def gpu_panel(data, error, width):
    if data is None or not data["gpus"]:
        message = error or ("No NVIDIA GPUs found" if data is not None else "Reading GPUs…")
        return Panel(Text(message, style=MUTED), title=Text("GPUs", GPU), title_align="left",
                     border_style=EDGE, style=PANEL_STYLE)

    gpus = data["gpus"]
    models = {gpu["name"].removeprefix("NVIDIA ") for gpu in gpus}
    shared_model = next(iter(models)) if len(models) == 1 else ""
    title = Text(f"GPUs  ·  {len(gpus)}", style=f"bold {GPU}")
    if shared_model:
        title.append(f" × {shared_model}", style=MUTED)
    wide = width >= 100
    owners = width >= 72
    bar_width = min(24, max(5, (width - (80 if wide else 65)) // 2))
    padding = 2 if wide else 1
    grid = Table(box=box.SIMPLE_HEAD, expand=True, padding=(0, padding), pad_edge=False,
                 show_edge=False, header_style=MUTED, border_style=EDGE)
    grid.add_column("GPU", no_wrap=True)
    if not shared_model:
        grid.add_column("Device", no_wrap=True, overflow="ellipsis", max_width=18)
        bar_width = max(4, bar_width - 8)
    grid.add_column("Utilization", no_wrap=True, ratio=1)
    grid.add_column("VRAM · GiB", no_wrap=True, ratio=1)
    grid.add_column("Temp", justify="right", no_wrap=True)
    if wide:
        grid.add_column("Power", justify="right", no_wrap=True)
    if owners:
        grid.add_column("Users", no_wrap=True, overflow="ellipsis", max_width=24 if wide else 16)

    for gpu in gpus:
        load = gpu.get("utilization.gpu")
        used = gpu.get("memory.used")
        total = gpu.get("memory.total")
        memory = 100 * used / total if used is not None and total else None
        temp = gpu.get("temperature.gpu")
        power = gpu.get("power.draw")
        users = gpu.get("users")
        load_cell = Text() if width < 55 else meter(load, GPU, bar_width).append(" ")
        load_cell.append(percent_text(load).rjust(4), f"bold {TEXT}")
        vram_cell = Text()
        if width >= 66:
            memory_color = "#ffd184" if memory is not None and memory >= 90 else GPU
            vram_cell.append_text(meter(memory, memory_color, bar_width)).append(" ")
        memory_text = f"{used / 1024:.1f}/{total / 1024:.1f}" if memory is not None else "—"
        vram_cell.append(memory_text.rjust(9), TEXT)
        row = [Text(f"{gpu['index']:02}", style=f"bold {TEXT}")]
        if not shared_model:
            row.append(Text(gpu["name"].removeprefix("NVIDIA ")))
        row.extend((
            load_cell,
            vram_cell,
            Text(f"{temp}°C" if temp is not None else "—", style="#ffd184" if temp is not None and temp >= 80 else MUTED),
        ))
        if wide:
            row.append(Text(f"{power} W" if power is not None else "—", style=MUTED))
        if owners:
            listing = "  ".join(f"{user}×{count}" if count > 1 else user for user, count in users.most_common()) if users else ""
            row.append(Text(listing or ("idle" if users is not None else "—"), style=MUTED))
        grid.add_row(*row)
    return Panel(grid, title=title, title_align="left", border_style=EDGE, style=PANEL_STYLE,
                 padding=(0, 2 if wide else 1))


def dashboard(snaps, gpu, error, width, window, remaining, offline, interval=None):
    now = time.time()
    status = Text(" USAGE", style=f"bold {TEXT}", no_wrap=True, overflow="ellipsis")
    status.append(f"  {'○ OFFLINE' if offline else '● LIVE'}", MUTED if offline else GPU)
    if width >= 68:
        status.append(f"  ·  Quota {'left' if remaining else 'used'}", MUTED)
    clock = Text(f"{datetime.fromtimestamp(now, KST):%H:%M:%S} KST", style=MUTED)
    if interval is not None:
        clock.append(f" · Auto {interval:g}s", TEXT)
    status.append(" " * max(1, width - status.cell_len - clock.cell_len - 1))
    status.append_text(clock)
    snapshots = snaps or (None, None)
    paired = width >= 68
    card_width = (width - 2) // 2 if paired else width
    card_height = None
    if paired and snaps:
        quota_rows = [sum(q is not None for q in (s.primary_quota, s.secondary_quota, *s.extra_quotas)) for s in snaps]
        largest = max(quota_rows)
        card_height = 6 + 3 * largest + max(0, largest - 1)
    claude = provider_panel(snapshots[0], "Claude Code", CLAUDE, window, remaining, offline, now, card_width, card_height)
    codex = provider_panel(snapshots[1], "Codex CLI", CODEX, window, remaining, offline, now, card_width, card_height)
    if paired:
        providers = Table.grid()
        providers.add_column(width=card_width)
        providers.add_column(width=2)
        providers.add_column(width=width - card_width - 2)
        providers.add_row(claude, "", codex)
    else:
        providers = Group(claude, Text(), codex)
    return Group(status, Text(), providers, Text(), gpu_panel(gpu, error, width))


def interactive(console, pool, claude, codex, args):
    snaps = gpu = None
    error = ""
    window = WINDOWS.index(args.window)
    offset = 0
    fetch_ai = pool.submit(collect_ai, claude, codex, args.offline)
    fetch_gpu = pool.submit(collect_gpu)
    next_ai = next_gpu = time.monotonic() + args.interval
    fd = sys.stdin.fileno()
    previous = termios.tcgetattr(fd)
    try:
        tty.setcbreak(fd)
        with Live(console=console, screen=True, auto_refresh=False) as live:
            while True:
                now = time.monotonic()
                if fetch_ai is not None and fetch_ai.done():
                    snaps = fetch_ai.result()
                    fetch_ai = None
                if fetch_gpu is not None and fetch_gpu.done():
                    gpu, error = fetch_gpu.result()
                    fetch_gpu = None
                if fetch_ai is None and now >= next_ai:
                    fetch_ai = pool.submit(collect_ai, claude, codex, args.offline)
                    next_ai = now + args.interval
                if fetch_gpu is None and now >= next_gpu:
                    fetch_gpu = pool.submit(collect_gpu)
                    next_gpu = now + args.interval

                width, height = console.size
                view = dashboard(snaps, gpu, error, width, WINDOWS[window], args.remaining, args.offline, args.interval)
                lines = console.render_lines(view, console.options.update(height=None), new_lines=True)
                body_height = max(1, height - 1)
                max_offset = max(0, len(lines) - body_height)
                offset = min(offset, max_offset)
                keys = " q Quit  r Refresh  m %  t Tokens" if width < 60 else " q Quit   r Refresh   m Used/Left   t Tokens"
                footer = Text(keys, style=MUTED, no_wrap=True)
                if max_offset:
                    footer.append("   j/k Scroll")
                footer.highlight_regex(r"(?<!\S)[qrmt](?=\s)|j/k", f"bold {TEXT}")
                body = Segments([segment for line in lines[offset : offset + body_height] for segment in line])
                live.update(Group(body, footer), refresh=True)

                if not select.select([fd], [], [], min(1.0, args.interval))[0]:
                    continue
                key = os.read(fd, 1)
                if key == b"\x1b" and select.select([fd], [], [], 0.03)[0]:
                    key += os.read(fd, 2)
                if key in (b"", b"q"):
                    return
                if key == b"r":
                    next_ai = next_gpu = 0
                    if not args.offline:
                        claude.trigger_api_refresh(force=True)
                        codex.trigger_api_refresh(force=True)
                elif key == b"m":
                    args.remaining = not args.remaining
                elif key == b"t":
                    window = (window + 1) % len(WINDOWS)
                elif key in (b"k", b"\x1b[A"):
                    offset = max(0, offset - 1)
                elif key in (b"j", b"\x1b[B"):
                    offset += 1
    finally:
        termios.tcsetattr(fd, termios.TCSADRAIN, previous)


def main():
    parser = argparse.ArgumentParser(prog="usage", description=__doc__)
    parser.add_argument("--once", action="store_true", help="print one snapshot")
    parser.add_argument("--json", action="store_true", help="write a structured snapshot")
    parser.add_argument("--offline", action="store_true", help="skip provider usage API calls")
    parser.add_argument("--remaining", "--left", action="store_true", help="show remaining quota percentages")
    parser.add_argument("-w", "--window", choices=WINDOWS, default="5h", help="token aggregation window")
    parser.add_argument("-i", "--interval", type=float, default=2.0, help="refresh interval in seconds (default: 2)")
    args = parser.parse_args()
    if not math.isfinite(args.interval) or args.interval < 0.5:
        parser.error("--interval must be at least 0.5 seconds")

    claude, codex = ClaudeCollector(), CodexCollector()
    console = Console()
    try:
        with ThreadPoolExecutor(max_workers=2) as pool:
            if not (args.once or args.json) and console.is_terminal and sys.stdin.isatty():
                interactive(console, pool, claude, codex, args)
            else:
                gpu_result = pool.submit(collect_gpu)
                snaps = collect_ai(claude, codex, args.offline, block_api=not args.offline)
                gpu, error = gpu_result.result()
                if args.json:
                    print(json.dumps({"providers": [snap.to_dict() for snap in snaps], "gpu": gpu, "gpu_error": error or None}))
                else:
                    console.print(dashboard(snaps, gpu, error, console.width, args.window, args.remaining, args.offline))
    except KeyboardInterrupt:
        return 130
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
