#!/bin/sh
# macOS 背光控制：调用自带 Swift + DisplayServices 调内置屏亮度；
# 亮度调到 0 会真正关闭内置屏背光；on 恢复上次亮度（无记录默认 60）。
op="${1:-list}"
screen="${2:-all}"
DIR="$(cd "$(dirname "$0")" && pwd)"
CONFIG_DIR="$(cd "$DIR/../../.." && pwd)"
STATE="$CONFIG_DIR/backlight_state.json"
if command -v swift >/dev/null 2>&1; then
  exec swift "$DIR/backlight.swift" "$op" "$screen" "$STATE"
fi
echo '{"code":-4,"msg":"swift unavailable on this mac","result":null}'
