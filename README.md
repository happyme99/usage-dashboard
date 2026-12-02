# usage

A Rust dashboard for Claude Code, Codex CLI, and NVIDIA GPUs.

![Usage dashboard preview](docs/preview.png)

*Rust terminal preview with anonymized usernames.*

## Install

Linux, Git, and a C compiler are required. The installer sets up Rust when missing and builds the binary. Existing Rust installations need version 1.88 or later.

```sh
curl -fsSL https://raw.githubusercontent.com/happyme99/usage-dashboard/main/install.sh | sh
```

Then run `usage` (or `~/.local/bin/usage`). Sign in through the Claude and Codex CLIs to see account quotas. GPU monitoring uses the NVIDIA driver directly.

## Work beside the monitor

Install `tmux`, run `usage`, and press **d**.

The dashboard moves to the top-right pane and focuses a work shell on the left. A second work pane sits below the monitor.

- Drag pane borders with the mouse to resize.
- Click a pane to focus it, or use `Ctrl+b`, then an arrow key.
- Focus the monitor and press **z** to toggle full-window zoom.
- `usage --dock` starts this layout directly.

The layout works in SSH and VS Code terminals. It stays within the terminal window.

## Controls

| Key | Action |
| --- | --- |
| `r` | Refresh usage and GPU data |
| `m` | Toggle used / remaining quota |
| `t` | Switch token window between 5h, 24h, and 7d |
| `d` | Dock at the top right |
| `z` | Zoom / restore the monitor pane |
| `j/k`, arrows | Scroll |
| `q` | Quit the monitor |

Quota reset dates use **KST (UTC+9)**. Local logs and GPUs refresh every 2 seconds by default. Usage APIs refresh about every 60 seconds.

```sh
usage --left           # Remaining quota
usage -i 5             # Refresh every 5 seconds
usage --once           # Print one snapshot
usage --offline        # Skip usage API requests
usage --json           # Structured output
```

NVML runs in a persistent worker with a 6-second timeout. Session logs are read incrementally, including handling partial writes, truncation, and file replacement.

## Build

```sh
cargo test
cargo build --release --locked
./target/release/usage
```
