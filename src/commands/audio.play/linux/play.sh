#!/bin/sh
# 播放预设音频：presets/ 目录按文件名排序，preset = 1-based 序号
export LC_ALL=C
preset="${1:-1}"
DIR="$(cd "$(dirname "$0")" && pwd)"
PDIR="$DIR/../presets"
case "$preset" in ''|*[!0-9]*) echo '{"code":-2,"msg":"bad preset","result":null}'; exit 0;; esac
if [ ! -d "$PDIR" ]; then echo '{"code":4,"msg":"no presets dir","result":null}'; exit 0; fi
n=0; f=""
for p in "$PDIR"/*; do
  [ -f "$p" ] || continue
  n=$((n + 1))
  if [ "$n" -eq "$preset" ]; then f="$p"; break; fi
done
if [ -z "$f" ]; then echo '{"code":4,"msg":"no such preset file","result":null}'; exit 0; fi
base=$(basename "$f")
if command -v paplay >/dev/null 2>&1 && paplay "$f" >/dev/null 2>&1; then
  printf '{"code":0,"msg":"ok","result":{"preset":%s,"file":"%s","via":"paplay"}}\n' "$preset" "$base"; exit 0
fi
if command -v aplay >/dev/null 2>&1 && aplay -q "$f" >/dev/null 2>&1; then
  printf '{"code":0,"msg":"ok","result":{"preset":%s,"file":"%s","via":"aplay"}}\n' "$preset" "$base"; exit 0
fi
if command -v mpv >/dev/null 2>&1 && mpv --no-video --really-quiet "$f" >/dev/null 2>&1; then
  printf '{"code":0,"msg":"ok","result":{"preset":%s,"file":"%s","via":"mpv"}}\n' "$preset" "$base"; exit 0
fi
echo '{"code":1,"msg":"no audio player (paplay/aplay/mpv) worked","result":null}'
