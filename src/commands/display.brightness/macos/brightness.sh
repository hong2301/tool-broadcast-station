#!/bin/sh
# macOS 亮度（0-100，可选指定屏幕）
# 优先用已安装的 brightness CLI（brew install brightness），没有则用内置 Swift 调 DisplayServices
level="$1"
screen="${2:-all}"
case "$level" in ''|*[!0-9]*) echo '{"code":-2,"msg":"bad level","result":null}'; exit 0;; esac
[ "$level" -gt 100 ] && level=100
DIR="$(cd "$(dirname "$0")" && pwd)"

if command -v brightness >/dev/null 2>&1; then
  val=$(awk -v l="$level" 'BEGIN { printf "%.2f", l / 100 }')
  if [ "$screen" != "all" ] && [ -n "$screen" ]; then
    brightness -d "$screen" "$val" >/dev/null 2>&1 && rc=0 || rc=$?
  else
    brightness "$val" >/dev/null 2>&1 && rc=0 || rc=$?
  fi
  if [ "$rc" -eq 0 ]; then
    printf '{"code":0,"msg":"ok","result":{"screens":[{"screen":"%s","brightness":%s}],"via":"brightness"}}\n' "$screen" "$level"
    exit 0
  fi
fi

if command -v swift >/dev/null 2>&1; then
  exec swift "$DIR/brightness.swift" "$level" "$screen"
fi

echo '{"code":-4,"msg":"no brightness method on this mac (need swift or brightness CLI)","result":null}'
