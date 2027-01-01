#!/usr/bin/env bash
set -eu
unset WAYLAND_DISPLAY WAYLAND_SOCKET SWAYSOCK DISPLAY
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
export WAYTOK_TASKS="$XDG_RUNTIME_DIR/tasks.json"
cat > "$WAYTOK_TASKS" <<'TASK'
[{"id":"demo","name":"demo","display":"wayland-9","trigger":{"kind":"point","x":12,"y":34},"actions":[{"kind":"wait","ms":10}],"interval":100,"delay":0,"count":1,"edge":false}]
TASK
display="$(find "$XDG_RUNTIME_DIR" -name 'wayland-*' -type s -printf '%f\n' | sort | head -1)"
core/target/debug/waytok-cli check demo "$display" | grep '"x":12'
core/target/debug/waytok-cli capture "$display" "$XDG_RUNTIME_DIR/frame.png"
test -s "$XDG_RUNTIME_DIR/frame.png"
core/target/debug/waytok-cli once demo "$display"
