#!/bin/sh
# 列出预设音频（audio.play/presets，按文件名排序；name = 去掉开头序号前缀和扩展名）
DIR="$(cd "$(dirname "$0")" && pwd)"
PDIR="$DIR/../../audio.play/presets"
export LC_ALL=C
out=""
i=0
if [ -d "$PDIR" ]; then
  for p in "$PDIR"/*; do
    [ -f "$p" ] || continue
    case "$p" in
      *.wav|*.mp3|*.m4a|*.ogg|*.aac|*.flac) ;;
      *) continue ;;
    esac
    i=$((i + 1))
    base=$(basename "$p")
    nm="${base%.*}"
    nm=$(printf '%s' "$nm" | sed 's/^[0-9][0-9_-]*//')
    [ -n "$nm" ] || nm="$base"
    nm=$(printf '%s' "$nm" | sed 's/\\/\\\\/g; s/"/\\"/g')
    if [ -n "$out" ]; then out="$out,"; fi
    out="$out{\"index\":$i,\"file\":\"$base\",\"name\":\"$nm\"}"
  done
fi
printf '{"code":0,"msg":"ok","result":{"presets":[%s]}}\n' "$out"
