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
printf '\nInstalled. Run usage (or ~/.local/bin/usage). Press d to open the browser monitor.\n'
