#!/bin/sh
# Linux 亮度（0-100，可选指定设备名）
level="$1"
screen="${2:-all}"
case "$level" in ''|*[!0-9]*) echo '{"code":-2,"msg":"bad level","result":null}'; exit 0;; esac
[ "$level" -gt 100 ] && level=100

if command -v brightnessctl >/dev/null 2>&1; then
  if [ "$screen" != "all" ] && [ -n "$screen" ]; then
    brightnessctl -d "$screen" set "${level}%" >/dev/null 2>&1 && rc=0 || rc=$?
  else
    brightnessctl set "${level}%" >/dev/null 2>&1 && rc=0 || rc=$?
  fi
  if [ "$rc" -eq 0 ]; then
    printf '{"code":0,"msg":"ok","result":{"screens":[{"screen":"%s","brightness":%s}],"via":"brightnessctl"}}\n' "$screen" "$level"
    exit 0
  fi
  echo '{"code":2,"msg":"brightnessctl failed","result":null}'
  exit 0
fi

echo '{"code":-4,"msg":"need brightnessctl (or a desktop brightness backend) on linux","result":null}'
