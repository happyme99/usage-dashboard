import io
import json
from pathlib import Path
import tempfile
import unittest
from datetime import datetime, timezone
from unittest.mock import patch

from rich.console import Console

from usage_dashboard import cli
from usage_dashboard.collectors import ClaudeCollector, CodexCollector

app = vars(cli)


class DashboardTest(unittest.TestCase):
    def test_compact_snapshot_keeps_both_providers_and_gpu_data(self):
        from usage_dashboard.collectors import ProviderSnapshot, QuotaWindow

        resets_at = datetime(2026, 12, 2, 18, 15, tzinfo=timezone.utc).timestamp()
        claude = ProviderSnapshot(
            "Claude Code", "claude",
            primary_quota=QuotaWindow("5h Window", 25, resets_at),
            secondary_quota=QuotaWindow("7d Weekly", 60, resets_at + 86400),
        )
        codex = ProviderSnapshot("Codex CLI", "codex")
        gpu = {"index": 0, "name": "NVIDIA RTX A6000", "utilization.gpu": 42, "memory.used": 1024, "memory.total": 2048}
        for width in (55, 68, 80, 104):
            with self.subTest(width=width):
                buffer = io.StringIO()
                console = Console(width=width, file=buffer, color_system=None)
                view = app["dashboard"]([claude, codex], {"gpus": [gpu]}, "", width, "5h", True, False, 2.0)
                console.print(view)
                output = buffer.getvalue()
                for value in ("Claude Code", "Codex CLI", "75.0%", "12/03 03:15 KST", "12/04 03:15 KST", "Auto 2s", "42%", "1.0/2.0"):
                    self.assertIn(value, output)
                self.assertRegex(output, r"12/03 03:15 KST[^\n]*\n│ +│[^\n]*\n│ +7d Weekly")

    def test_gpu_collection_keeps_user_counts_without_process_arguments(self):
        response = {"gpus": [{"index": 0, "name": "RTX", "processes": [
            {"username": "alice", "full_command": ["python", "1"]}, {"username": "alice"},
        ]}]}
        with patch("subprocess.run") as run:
            run.return_value.stdout = json.dumps(response)
            data, error = app["collect_gpu"]()

        self.assertEqual(error, "")
        self.assertEqual(data["gpus"][0]["users"], {"alice": 2})
        self.assertNotIn("processes", data["gpus"][0])

    def test_session_usage_survives_cached_reads_and_appended_logs(self):
        now = datetime.now(timezone.utc)
        timestamp = now.isoformat()
        claude_event = {
            "timestamp": timestamp,
            "message": {"id": "first", "model": "claude-test", "usage": {
                "input_tokens": 100, "cache_read_input_tokens": 20, "output_tokens": 10,
            }},
        }
        codex_event = {
            "timestamp": timestamp, "type": "event_msg", "payload": {
                "type": "token_count", "rate_limits": {
                    "primary": {"used_percent": 42, "resets_at": now.timestamp() + 3600},
                },
                "info": {"last_token_usage": {
                    "input_tokens": 100, "cached_input_tokens": 20, "output_tokens": 10,
                }},
            },
        }
        with tempfile.TemporaryDirectory() as directory:
            claude_path = Path(directory) / "claude.jsonl"
            codex_path = Path(directory) / "codex.jsonl"
            claude_path.write_text((json.dumps(claude_event) + "\n") * 2 + "bad JSON\n")
            codex_path.write_text(
                json.dumps({"type": "turn_context", "payload": {"model": "codex-test"}}) + "\n"
                + json.dumps(codex_event) + "\n"
            )
            claude = ClaudeCollector()
            claude.CREDS_PATH = str(Path(directory) / "missing")
            claude.PROJECTS_GLOB = str(claude_path)
            codex = CodexCollector()
            codex.SESSIONS_GLOB = str(codex_path)
            claude_event["message"]["id"] = "second"
            for collector, path, event, expected, model in (
                (claude, claude_path, claude_event, 130, "claude-test"),
                (codex, codex_path, codex_event, 110, "codex-test"),
            ):
                with self.subTest(provider=model):
                    first = collector.collect(now.timestamp(), offline=True)
                    second = collector.collect(now.timestamp(), offline=True)
                    self.assertEqual(first.to_dict(), second.to_dict())
                    self.assertEqual(first.tokens_5h.total_tokens, expected)
                    self.assertEqual(first.tokens_5h.turns, 1)
                    self.assertEqual(first.active_model, model)
                    if model == "codex-test":
                        self.assertEqual(first.primary_quota.used_percent, 42)
                    with path.open("a") as stream:
                        stream.write(json.dumps(event) + "\n")
                    updated = collector.collect(now.timestamp(), offline=True)
                    self.assertEqual(updated.tokens_5h.total_tokens, expected * 2)
                    self.assertEqual(updated.tokens_5h.turns, 2)



if __name__ == "__main__":
    unittest.main()
