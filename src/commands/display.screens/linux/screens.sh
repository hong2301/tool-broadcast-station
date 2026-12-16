#!/bin/sh
# 列屏幕（Linux：/sys/class/backlight）。输出 {"code":0,"msg":"ok","result":{"screens":[...]}}
i=0
first=1
out=""
for d in /sys/class/backlight/*; do
  [ -d "$d" ] || continue
  nm=$(basename "$d")
  cur=$(cat "$d/brightness" 2>/dev/null)
  mx=$(cat "$d/max_brightness" 2>/dev/null)
  [ -z "$cur" ] && cur=0
  [ -z "$mx" ] && mx=100
  if [ "$mx" -gt 0 ] 2>/dev/null; then
    pct=$(( cur * 100 / mx ))
  else
    pct=0
  fi
  [ $first -eq 1 ] || out="$out,"
  out="$out{\"index\":$i,\"device\":\"$nm\",\"name\":\"$nm\",\"controllable\":true,\"via\":\"backlight\",\"brightness\":$pct,\"max\":100}"
  i=$((i + 1))
  first=0
done
printf '{"code":0,"msg":"ok","result":{"screens":[%s]}}\n' "$out"
