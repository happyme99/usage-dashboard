import io
import json
import unittest
from datetime import datetime, timezone
from unittest.mock import patch

from rich.console import Console

from usage_dashboard import cli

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


if __name__ == "__main__":
    unittest.main()
