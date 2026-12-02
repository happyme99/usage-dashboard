"""Compact token counts and quota reset countdowns."""
from typing import Optional


def fmt_tokens(n: int) -> str:
    if n >= 1_000_000_000:
        return f"{n / 1_000_000_000:.2f}B"
    if n >= 1_000_000:
        return f"{n / 1_000_000:.2f}M"
    if n >= 1_000:
        return f"{n / 1_000:.1f}K"
    return str(n)


def fmt_countdown(resets_at: Optional[float], now: float, used_pct: Optional[float] = None) -> str:
    if resets_at is None:
        if used_pct is not None and used_pct <= 0.01:
            return "avail"
        return "—"
    delta = int(resets_at - now)
    if delta <= 0:
        return "resetting..."
    days, rem = divmod(delta, 86400)
    hours, rem = divmod(rem, 3600)
    mins, secs = divmod(rem, 60)
    if days > 0:
        return f"{days}d {hours}h"
    if hours > 0:
        return f"{hours}h {mins:02d}m"
    return f"{mins}m {secs:02d}s"
