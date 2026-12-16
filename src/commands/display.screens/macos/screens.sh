#!/bin/sh
# 列屏幕（只读，无副作用）。输出 {"code":0,"msg":"ok","result":{"screens":[...]}}
DIR="$(cd "$(dirname "$0")" && pwd)"
if command -v swift >/dev/null 2>&1; then
  exec swift "$DIR/brightness.swift" list
fi
echo '{"code":-4,"msg":"need swift on this mac to list screens","result":null}'
