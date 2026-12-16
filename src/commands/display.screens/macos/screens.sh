#!/bin/sh
# 列屏幕（只读，无副作用）。输出 {"code":0,"msg":"ok","result":{"screens":[...]}}
# brightness.swift 属于 display.brightness 命令的部署目录（同级），不在本命令目录下：
#   tools/display.screens/macos/screens.sh  →  ../../display.brightness/macos/brightness.swift
DIR="$(cd "$(dirname "$0")" && pwd)"
SW="$DIR/brightness.swift"
[ -f "$SW" ] || SW="$DIR/../../display.brightness/macos/brightness.swift"
if [ -f "$SW" ] && command -v swift >/dev/null 2>&1; then
  exec swift "$SW" list
fi
echo '{"code":-4,"msg":"need swift and display.brightness/macos/brightness.swift to list screens","result":null}'
