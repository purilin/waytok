#!/usr/bin/env bash
set -eu
export XDG_RUNTIME_DIR="$(mktemp -d)"
export WLR_BACKENDS=headless WLR_RENDERER=pixman WAYTOK_HEADLESS_TEST=yes
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT

for width in 800 1024; do
  echo "output * mode ${width}x600" > "$XDG_RUNTIME_DIR/$width.conf"
  sway -c "$XDG_RUNTIME_DIR/$width.conf" &
  pid=$!
  for _ in {1..100}; do
    kill -0 "$pid"
    socket="$(find "$XDG_RUNTIME_DIR" -name "sway-ipc.*.$pid.sock" -print -quit)"
    if [[ -n "$socket" ]] && swaymsg -s "$socket" -t get_outputs >/dev/null 2>&1; then break; fi
    sleep .1
  done
done
cargo test --locked --manifest-path core/Cargo.toml --test headless -- --ignored
