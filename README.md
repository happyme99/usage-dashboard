# usage

A Rust dashboard for Claude Code, Codex CLI, and NVIDIA GPUs.

![Usage dashboard preview](docs/dashboard-preview.png)

## Install

Linux, Git, curl, and a C compiler are required. The installer sets up Rust when missing and builds the binary. Existing Rust installations need version 1.88 or later.

```sh
curl -fsSL https://raw.githubusercontent.com/happyme99/usage-dashboard/main/install.sh | sh
```

Run `usage` (or `~/.local/bin/usage`). Sign in through the Claude and Codex CLIs to see account quotas. GPU monitoring uses the NVIDIA driver directly.

## Beside your Codex terminal in VS Code

The **Usage Dashboard** extension puts the monitor in VS Code's right-hand Secondary Side Bar, within your existing window. Keep working in the terminal while its data updates.

The installer installs the extension when the VS Code CLI is available. Otherwise, run **Extensions: Install from VSIX** and choose `~/.local/share/usage-dashboard/usage-dashboard.vsix`. VS Code 1.106+ is required.

- Run `usage` and press **d**, or run `usage --vscode`.
- You can also run **Usage: Show Monitor** from the Command Palette.
- Drag the sidebar boundary to resize it.
- The monitor opens beside your work and returns keyboard focus to the terminal.
- Its **Terminal** button returns focus to your terminal.
- If the executable is installed elsewhere, set **Usage Dashboard: Executable** in VS Code's remote settings.

The extension runs alongside the Rust backend on the SSH host and carries data through VS Code's webview messaging.

## Controls

| Key | Action |
| --- | --- |
| `r` | Refresh usage and GPU data |
| `m` | Toggle used / remaining quota |
| `t` | Switch token window between 5h, 24h, and 7d |
| `d` | Show the VS Code sidebar |
| `q` | Quit the terminal dashboard |

The default quota mode is **Left** (remaining). Press `m` to switch to Used.

HD animation keeps at most one frame awaiting the terminal's response. A slow SSH connection or image renderer automatically reduces the frame rate instead of accumulating old frames ahead of usage updates and keyboard input. Each frame is sent as one buffered write; resolution and scene detail stay unchanged.

The Molecular Binding scene appears below the GPUs in the same card style, using the same native terminal font, heading weight, muted labels, background, and border palette. In [VS Code 1.110+](https://code.visualstudio.com/updates/v1_110/#kitty-graphics-protocol) (or another supported terminal with Kitty graphics), Rust draws the scene itself as **live 1104 × 258 pixels at up to 30 FPS**; the footer shows **Live HD**. Every frame is calculated from 3D points, with antialiasing, depth occlusion, surface lighting, thin molecule bonds, and contact pulses. The binding cycle takes eight seconds while rotation continues independently, without a video loop resetting. No GIF frames or video decoder are used. See the [live terminal preview](docs/terminal-hd-preview.png) and [renderer details](assets/README.md).

In VS Code workspace settings, enable:

```json
{
  "terminal.integrated.enableImages": true,
  "terminal.integrated.gpuAcceleration": "on"
}
```

After changing these settings, open a **new terminal tab** and run `usage`; an existing terminal can retain its old renderer even after restarting the command. The footer must show **Live HD** for pixel rendering. If it still shows **Dots**, save your work and run **Developer: Reload Window** from the Command Palette, then open a new terminal. Image rendering requires WebGL; unsupported terminals, including tmux sessions, automatically use the shaded dot renderer. The terminal dashboard fits one screen: quota cards become more compact when needed, and the complete molecular scene shrinks to the remaining space without cropping or scrolling. Very small terminals show a resize/sidebar hint. The VS Code sidebar opened with `d` supports scrolling and omits the animation. `usage --web` uses the live Canvas banner.

Reset dates include their weekday in **KST (UTC+9)**, such as `12/06 (Sun) 21:59 KST · 4d 5h`. Local logs and GPUs refresh every 2 seconds by default.

Usage APIs share a private cache across monitors and refresh at most once every 60 seconds per account. HTTP 429 responses trigger a shared 5–30 minute backoff (or longer when requested by the server). Manual refresh respects this cooldown. During temporary failures, the last successful quota stays visible, including after restarting the monitor. Provider cards omit cache/source footers; diagnostic notes remain available in `usage --json`. If no successful quota has been saved yet, it remains unavailable until the API recovers. Authentication failures require signing in through the CLI again.

```sh
usage --vscode         # Show monitor beside the work terminal
usage --remaining=false # Start with used quota
usage -i 5             # Refresh every 5 seconds
usage --once           # Print one snapshot
usage --offline        # Skip usage API requests
usage --json           # Structured output
usage --web            # Optional standalone browser view
```

NVML runs in a persistent worker with a 6-second timeout. Session logs are read incrementally, including handling partial writes, truncation, and file replacement.

## Canvas banner

Open [web/molecular-banner.html](web/molecular-banner.html) directly in a browser. This self-contained, dependency-free live scene keeps a **1104 × 258** aspect ratio and cycles through approach, binding, two subtle contact pulses, and release in **8 seconds**, with independent continuous rotation. It uses a vertical, twisted teal dot column, perspective, surface lighting, a gold ring-shaped molecule, and a thin scientific instrument frame. Playback supports pause and reduced motion and stops rendering while its tab is hidden.

![Molecular binding banner](docs/molecular-banner-preview.png)

Copy the HTML file to your site, then embed it:

```html
<div style="width:100%;max-width:1104px;aspect-ratio:1104/258">
  <iframe src="molecular-banner.html" title="Molecular binding animation"
    style="display:block;width:100%;height:100%;border:0"></iframe>
</div>
```

Run `node --test web/molecular-banner.test.js` for the animation and playback checks.

## Build

```sh
cargo test
cargo build --release --locked
./target/release/usage
```

Run `node --test vscode/extension.test.js` to check the extension against the built backend.

To rebuild the extension package, run `node scripts/package-vscode.mjs` with `zip` installed.
