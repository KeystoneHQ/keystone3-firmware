#!/usr/bin/env bash
# Drive the simulator through a stateless ZIP 48 spend, with nothing imported.
#
# Provisions an account, unlocks it, feeds the device a PCZT that carries its own
# descriptor, and signs it -- asserting at each step on what the device logged, and
# leaving screenshots and the device's reply behind for inspection.
#
# Needs: a simulator binary in $SIM, and xvfb-run, xdotool, ImageMagick, zbar and
# Python on PATH. See README.md.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SIM="${SIM:?set SIM to a cypherpunk simulator binary}"
# Checking the reply is not optional: without it a run establishes only that the
# device answered, which a device signing with the wrong key also does.
VERIFY="${VERIFY:?set VERIFY to a stateless_reply binary; \`cargo build --release -p stateless_reply\` builds one}"
OUT="${OUT:-$PWD/stateless-signing-run}"
PIN="${PIN:-111111}"

# Where the Nix wrapper puts the writable copy of the simulator's assets.
STATE="${XDG_STATE_HOME:-$HOME/.local/state}/keystone-simulator/$(basename "$SIM")"

fail() { echo "FAIL: $*" >&2; exit 1; }

rm -rf "$OUT"
mkdir -p "$OUT"
LOG="$OUT/sim.log"

# A fresh device every run, so the test never passes on a wallet left by the last one.
# This is what the package's own wrapper does on first launch; doing it here instead
# avoids starting the simulator twice, and a simulator started only to seed a directory
# does not exit on its own.
PKG="$(dirname "$(dirname "$SIM")")"
[ -d "$PKG/share/ui_simulator" ] || fail "no ui_simulator assets in $PKG"
rm -rf "$STATE"
mkdir -p "$STATE"
cp -R "$PKG/share/ui_simulator" "$STATE/"
chmod -R u+w "$STATE/ui_simulator"

python3 "$HERE/plant_account.py" "$STATE/ui_simulator" "$PIN" > "$OUT/planted.txt"
cp "$HERE/spend-fragments.txt" "$STATE/ui_simulator/assets/qrcode_data.txt"

# Line-buffered, or the log only lands at exit and `await` is blind.
KEYSTONE_SIMULATOR_QR_FILE=1 stdbuf -oL -eL "$SIM" > "$LOG" 2>&1 &
SIM_PID=$!
trap 'kill $SIM_PID 2>/dev/null || true' EXIT

await() {
  local pattern="$1" limit="${2:-30}" waited=0
  while ! grep -qE "$pattern" "$LOG" 2>/dev/null; do
    # A dead device will never log anything again, so say so rather than waiting out
    # the limit. `CountDownTimerChangeLabelTextHandler` on the backtrace is the known
    # one: a countdown timer writes to a label whose view has already been freed. It
    # is in shared UI code rather than anything this test exercises, and it fires on
    # timing, so a rerun often gets through.
    if ! kill -0 "$SIM_PID" 2>/dev/null; then
      tail -20 "$LOG" >&2
      fail "the simulator died while waiting for /$pattern/"
    fi
    sleep 0.5
    waited=$((waited + 1))
    [ "$waited" -le $((limit * 2)) ] || { tail -20 "$LOG" >&2; fail "timed out waiting for /$pattern/"; }
  done
}

# The firmware prints a screen's name two ways — `open view <name>` when a view is
# pushed, and `name=<name>` when one handles a signal — and which of the two arrives
# first depends on the screen. Matching either keeps the wait off that detail. The
# optional spaces cover the `name = <name>` that 3.0.4 printed from its id-to-name
# lookup, before 3.1.4 moved the logging to the call sites.
awaitScreen() { await "open view $1|name ?= ?$1"; }

awaitScreen SCREEN_INIT
# By PID, so an instance left behind by an interrupted run cannot be the one the taps
# go to. Searching by name alone would pick whichever matched first.
WIN=$(xdotool search --sync --pid "$SIM_PID" --name "TFT Simulator" | head -1)
[ -n "$WIN" ] || fail "no simulator window for pid $SIM_PID"
eval "$(xdotool getwindowgeometry --shell "$WIN" | sed -n 's/^\(X\|Y\)=/WIN_\1=/p')"

shot() { import -window "$WIN" "$OUT/$1.png"; }

# LVGL samples the pointer on a timer, so a press and release in the same instant is
# never seen as pressed. Every tap holds the button across several samples.
tap() {
  xdotool mousemove $((WIN_X + $1)) $((WIN_Y + $2))
  sleep 0.15
  xdotool mousedown 1
  sleep 0.25
  xdotool mouseup 1
  sleep 0.35
}

pin_x() { case "$1" in 1|4|7) echo 84;; 2|5|8|0) echo 239;; *) echo 396;; esac; }
pin_y() { case "$1" in 1|2|3) echo 448;; 4|5|6) echo 522;; 7|8|9) echo 596;; 0) echo 670;; esac; }
enter_pin() {
  local base="$1" d
  for (( i = 0; i < ${#PIN}; i++ )); do
    d="${PIN:$i:1}"
    tap "$(pin_x "$d")" "$(( $(pin_y "$d") + base ))"
  done
}

awaitScreen SCREEN_LOCK
shot 01-lock
enter_pin 0
awaitScreen SCREEN_HOME
sleep 2
shot 02-home

# The scanner, bottom right. `KEYSTONE_SIMULATOR_QR_FILE` makes it read the fragments
# from the assets file rather than looking for a camera.
tap 388 710
await "prepare_qrcode"
awaitScreen SCREEN_TRANSACTION_DETAIL
sleep 5
shot 03-review

read_parts=$(grep -c "qrString read" "$LOG" || true)
[ "$read_parts" -ge 10 ] || fail "the device read only $read_parts fragments"

# "Swipe to confirm": drag the knob the width of its track.
xdotool mousemove $((WIN_X + 87)) $((WIN_Y + 743))
sleep 0.2
xdotool mousedown 1
for x in 120 160 200 240 280 320 360 400; do
  xdotool mousemove $((WIN_X + x)) $((WIN_Y + 743))
  sleep 0.08
done
sleep 0.3
xdotool mouseup 1
sleep 3
shot 04-passcode

# The signing pad sits lower than the lock screen's.
enter_pin 84
sleep 8
shot 05-signed

# The signed PCZT comes back as an animated QR, so collect frames and decode them.
mkdir -p "$OUT/frames"
for n in $(seq -w 1 30); do
  import -window "$WIN" "$OUT/frames/frame-$n.png"
  sleep 0.25
done
for f in "$OUT/frames"/*.png; do
  zbarimg --raw -q "$f" 2>/dev/null || true
done | tr 'A-Z' 'a-z' | grep '^ur:zcash-pczt/' | sort -u > "$OUT/signed-fragments.txt"

parts=$(wc -l < "$OUT/signed-fragments.txt")
[ "$parts" -ge 5 ] || fail "decoded only $parts fragments from the device's reply"

# The seed `plant_account.py` planted, which is the device's half of the wallet and
# so the key its signature has to be under.
SEED=$(sed -n 's/^seed //p' "$OUT/planted.txt")
"$VERIFY" "$HERE/spend-fragments.txt" "$OUT/signed-fragments.txt" "$SEED" \
  || fail "the device's reply did not check out"

# The device's own error forms, rather than anything containing "error": SDL warns
# about an unset XDG_RUNTIME_DIR on a bare X server, which says nothing about the
# transaction.
if grep -qE "error code: [1-9]|error message:" "$LOG"; then
  grep -nE "error code: [1-9]|error message:" "$LOG" >&2
  fail "the device reported an error; see $LOG"
fi

echo "PASS: reviewed and signed a stateless spend with nothing imported"
echo "  $parts fragments of the device's reply in $OUT/signed-fragments.txt"
echo "  screenshots in $OUT"
