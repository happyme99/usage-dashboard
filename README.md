# usage

Claude Code, Codex CLI, and NVIDIA GPU usage in one terminal.

![Usage dashboard preview](docs/preview.png)

*Actual dashboard rendering with example data.*

## Run

Requires Linux, Python 3.10+, [uv](https://docs.astral.sh/uv/getting-started/installation/), and Git. Sign in through the Claude and Codex CLIs to see your account usage. GPU monitoring requires an NVIDIA driver.

Install and run with one command.

```sh
uvx --from git+https://github.com/happyme99/usage-dashboard.git usage
```

For a permanent `usage` command, install once.

```sh
uv tool install git+https://github.com/happyme99/usage-dashboard.git
```

## Usage

- Five-hour and weekly quotas, reset times in KST, and token counts.
- GPU utilization, VRAM, temperature, power, and users.
- GPU and local logs refresh every 2 seconds by default. Quota APIs refresh about every 60 seconds, with Codex preferring recent session logs.
- `r` refresh · `m` used/remaining · `t` time window · `j/k` scroll · `q` quit.

```sh
usage --left           # Show remaining quota
usage -i 5             # Refresh every 5 seconds
usage --once           # Print one snapshot
usage --offline        # Read local logs without usage API calls
usage --json           # Output JSON
```
