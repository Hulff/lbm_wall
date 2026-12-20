#!/usr/bin/env bash
# Sample CPU (% of one core), RSS (KB), and lbm_wall frame count delta over SECS.
# Usage: scripts/measure.sh PID [SECONDS=60] [SOCKET]
set -euo pipefail

PID="${1:-}"
SECS="${2:-60}"
SOCK="${3:-${XDG_RUNTIME_DIR:-/tmp}/lbm_wall.sock}"

if [[ -z "$PID" || ! -r "/proc/$PID/stat" ]]; then
    echo "usage: $0 PID [SECONDS=60] [SOCKET]" >&2
    exit 1
fi

read_ticks() {
    awk '{print $14 + $15}' "/proc/$PID/stat"
}

read_rss_kb() {
    awk '/^VmRSS:/ {print $2}' "/proc/$PID/status"
}

read_frames() {
    if [[ -S "$SOCK" ]] && command -v lbm_wall >/dev/null 2>&1; then
        lbm_wall ctl --socket "$SOCK" status | sed -n 's/.*"frames":\([0-9]*\).*/\1/p'
    elif [[ -S "$SOCK" && -x target/release/lbm_wall ]]; then
        target/release/lbm_wall ctl --socket "$SOCK" status | sed -n 's/.*"frames":\([0-9]*\).*/\1/p'
    else
        echo "n/a"
    fi
}

CLK=$(getconf CLK_TCK)
T0=$(read_ticks)
F0=$(read_frames)
R0=$(read_rss_kb)

echo "Sampling PID $PID for ${SECS}s (start: ticks=$T0 rss=${R0}kB frames=$F0)..."
sleep "$SECS"

if [[ ! -r "/proc/$PID/stat" ]]; then
    echo "PID $PID exited during sampling" >&2
    exit 1
fi

T1=$(read_ticks)
F1=$(read_frames)
R1=$(read_rss_kb)

DT=$((T1 - T0))
CPU=$(awk -v dt="$DT" -v clk="$CLK" -v s="$SECS" 'BEGIN { printf "%.3f", (dt / clk) / s * 100.0 }')
if [[ "$F0" =~ ^[0-9]+$ && "$F1" =~ ^[0-9]+$ ]]; then
    DF=$((F1 - F0))
else
    DF="n/a"
fi

echo "Result over ${SECS}s: cpu=${CPU}% (of 1 core), rss=${R1}kB, frames_delta=${DF}"
