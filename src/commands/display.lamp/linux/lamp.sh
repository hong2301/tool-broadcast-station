#!/bin/sh
# 屏幕当灯（调用本机已部署的 screen-lamp 工具）
# op=on: 先关旧灯，再按 screen（all 或 0,1 列表）逐屏启动铺色窗口；op=off: 全关
op="${1:-on}"
screen="${2:-all}"
color="${3:-white}"

EXE=""
for c in "$(command -v screen-lamp 2>/dev/null)" /usr/local/bin/screen-lamp /usr/bin/screen-lamp; do
  if [ -n "$c" ] && [ -x "$c" ]; then EXE="$c"; break; fi
done
if [ -z "$EXE" ]; then
  echo '{"code":4,"msg":"screen-lamp not installed","result":null}'
  exit 0
fi

if [ "$op" = "off" ]; then
  out=$("$EXE" off 2>/dev/null)
  if [ -n "$out" ]; then printf '%s\n' "$out"; else echo '{"code":0,"msg":"closed","result":null}'; fi
  exit 0
fi
if [ "$op" != "on" ]; then
  echo '{"code":2,"msg":"bad op (on|off)","result":null}'
  exit 0
fi

safe_color=$(printf '%s' "$color" | tr -d '"\\')
"$EXE" off >/dev/null 2>&1 || true
sleep 0.8   # kill is async: wait until old screen-lamp processes are gone before starting new ones

list=""
case "$screen" in
  ""|"all"|"ALL") list="all" ;;
  *)
    old_ifs="$IFS"; IFS=','
    for p in $screen; do
      t=$(printf '%s' "$p" | tr -cd '0-9')
      [ -z "$t" ] && continue
      if [ -z "$list" ]; then list="$t"; else list="$list,$t"; fi
    done
    IFS="$old_ifs"
    ;;
esac
if [ -z "$list" ]; then
  echo '{"code":2,"msg":"bad screen (all|index[,index])","result":null}'
  exit 0
fi

sleep 0.3
if [ "$list" = "all" ]; then
  setsid "$EXE" on --all --color "$safe_color" >/dev/null 2>&1 &
  printf '{"code":0,"msg":"started","result":{"screens":"all","color":"%s"}}\n' "$safe_color"
  exit 0
fi

old_ifs="$IFS"; IFS=','
for idx in $list; do
  setsid "$EXE" on --screen "$idx" --color "$safe_color" >/dev/null 2>&1 &
done
IFS="$old_ifs"
printf '{"code":0,"msg":"started","result":{"screens":"%s","color":"%s"}}\n' "$list" "$safe_color"
