# usage

A Rust dashboard for Claude Code, Codex CLI, and NVIDIA GPUs.

![Usage dashboard preview](docs/preview.png)

*Browser preview with anonymized usernames.*

## Install

Linux, Git, and a C compiler are required. The installer sets up Rust when missing and builds the binary. Existing Rust installations need version 1.88 or later.

```sh
curl -fsSL https://raw.githubusercontent.com/happyme99/usage-dashboard/main/install.sh | sh
```

Run `usage` (or `~/.local/bin/usage`). Sign in through the Claude and Codex CLIs to see account quotas. GPU monitoring uses the NVIDIA driver directly.

## A separate monitor window

Run `usage` and press **d**, or run `usage --web`.

The monitor starts in the background, prints its browser link, and returns to your shell. Open the link, then click **Float**.

- Browsers supporting Document Picture-in-Picture, including Chrome, use an always-on-top window. [Chrome documentation](https://developer.chrome.com/docs/web-platform/document-picture-in-picture)
- Other browsers open a regular, resizable popup.
- Drag the window to your preferred corner and resize its edges.
- Close the floating window to return the monitor to its browser tab.
- Close all dashboard tabs to let its background service stop after two minutes.

The browser and terminal share the same dark palette, provider cards, usage bars, and GPU table.

### SSH and VS Code

The service listens on `127.0.0.1` on the remote machine. In VS Code's **Ports** panel, forward the port printed by `usage`, then open its browser link. If VS Code assigns a different local port, replace only the link's port and keep the full path.

With plain SSH, use `ssh -N -L LOCAL_PORT:127.0.0.1:REMOTE_PORT HOST`, then open the printed link using `LOCAL_PORT`.

Each launch uses a private random URL. Initial browser connection is allowed for ten minutes. The server exits after two minutes without dashboard requests.

## Controls

| Key | Action |
| --- | --- |
| `r` | Refresh usage and GPU data |
| `m` | Toggle used / remaining quota |
| `t` | Switch token window between 5h, 24h, and 7d |
| `d` | Open the browser from the terminal, or float it from the browser |
| `j/k`, arrows | Scroll the terminal dashboard |
| `q` | Quit the terminal dashboard |

Quota reset dates use **KST (UTC+9)**. Local logs and GPUs refresh every 2 seconds by default. Usage APIs refresh about every 60 seconds.

```sh
usage --web            # Separate browser monitor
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
