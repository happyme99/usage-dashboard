#!/bin/sh
set -eu

cargo_bin=$(command -v cargo || true)
if [ -z "$cargo_bin" ] && [ -x "$HOME/.cargo/bin/cargo" ]; then
    cargo_bin="$HOME/.cargo/bin/cargo"
fi
if [ -z "$cargo_bin" ]; then
    curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --no-modify-path
    cargo_bin="$HOME/.cargo/bin/cargo"
fi

"$cargo_bin" install --git https://github.com/happyme99/usage-dashboard.git --locked --force --root "$HOME/.local"
extension_dir="$HOME/.local/share/usage-dashboard"
mkdir -p "$extension_dir"
curl -fsSL https://raw.githubusercontent.com/happyme99/usage-dashboard/main/vscode/usage-dashboard.vsix -o "$extension_dir/usage-dashboard.vsix.download"
mv "$extension_dir/usage-dashboard.vsix.download" "$extension_dir/usage-dashboard.vsix"
code_cli=$(command -v code || true)
if [ -z "$code_cli" ]; then
    for candidate in "$HOME"/.vscode-server/cli/servers/*/server/bin/remote-cli/code; do
        if [ -x "$candidate" ]; then code_cli="$candidate"; fi
    done
fi
if [ -n "$code_cli" ] && "$code_cli" --install-extension "$extension_dir/usage-dashboard.vsix" --force; then
    printf '\nVS Code sidebar installed. Run usage, then press d.\n'
else
    printf '\nRun Extensions: Install from VSIX in VS Code and choose %s.\n' "$extension_dir/usage-dashboard.vsix"
fi
