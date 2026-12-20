#!/bin/sh
# RustDesk launcher for macOS (status / on / off).
# Output unified JSON {"code":0,"msg":"ok","result":{...}}
OP="${1:-status}"

out() { printf '%s\n' "$1"; exit 0; }

case "$OP" in
  status|on|off) ;;
  *) out '{"code":2,"msg":"bad op (status|on|off)","result":null}' ;;
esac

APP="/Applications/RustDesk.app"
if [ ! -d "$APP" ] && [ -d "$HOME/Applications/RustDesk.app" ]; then
  APP="$HOME/Applications/RustDesk.app"
fi
EXE="$APP/Contents/MacOS/RustDesk"

if [ ! -x "$EXE" ]; then
  out "{\"code\":4,\"msg\":\"RustDesk 未安装\",\"result\":{\"installed\":false,\"running\":false,\"op\":\"$OP\"}}"
fi

VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP/Contents/Info.plist" 2>/dev/null | tr -cd '0-9A-Za-z._+-')"
[ -n "$VERSION" ] || VERSION="unknown"
APPQ="$(printf '%s' "$APP" | sed "s/'/'\\\\''/g")"

# PIDs of processes launched from this app bundle (main app / internal service helper)
app_pids() {
  ps -axo pid=,args= 2>/dev/null | awk -v pfx="$APP/Contents/MacOS/" 'index($0, pfx) > 0 && $0 !~ /awk -v pfx/' | awk '{print $1}'
}

is_running() {
  [ -n "$(app_pids)" ]
}

json_result() {
  # $1=code $2=msg $3=op $4=running(true|false)
  out "{\"code\":$1,\"msg\":\"$2\",\"result\":{\"installed\":true,\"running\":$4,\"op\":\"$3\",\"path\":\"$APPQ\",\"version\":\"$VERSION\"}}"
}

if [ "$OP" = "status" ]; then
  if is_running; then R=true; else R=false; fi
  json_result 0 ok status "$R"
fi

stop_deskflow() {
  # Turning on RustDesk also closes DeskFlow (built-in, no external deskflow.off call).
  for da in /Applications/Deskflow.app /Applications/DeskFlow.app "$HOME/Applications/Deskflow.app" "$HOME/Applications/DeskFlow.app"; do
    [ -d "$da" ] || continue
    dname="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleName' "$da/Contents/Info.plist" 2>/dev/null | tr -d '"\\' | tr '\n' ' ')"
    [ -n "$dname" ] || dname="$(basename "$da" .app)"
    /usr/bin/osascript -e "tell application \"$dname\" to quit" >/dev/null 2>&1 || true
    sleep 0.4
    pids="$(ps -axo pid=,args= 2>/dev/null | awk -v pfx="$da/Contents/MacOS/" 'index($0, pfx) > 0 && $0 !~ /awk -v pfx/' | awk '{print $1}')"
    if [ -n "$pids" ]; then
      kill $pids 2>/dev/null || true
      sleep 0.4
      pids="$(ps -axo pid=,args= 2>/dev/null | awk -v pfx="$da/Contents/MacOS/" 'index($0, pfx) > 0 && $0 !~ /awk -v pfx/' | awk '{print $1}')"
      if [ -n "$pids" ]; then kill -9 $pids 2>/dev/null || true; sleep 0.3; fi
    fi
  done
}

if [ "$OP" = "on" ]; then
  stop_deskflow
  if is_running; then json_result 0 ok on true; fi
  /usr/bin/open "$APP" >/dev/null 2>&1 || {
    json_result 1 'open_failed' on false
  }
  i=0
  while [ "$i" -lt 20 ]; do
    sleep 0.2
    if is_running; then json_result 0 ok on true; fi
    i=$((i + 1))
  done
  json_result 1 'start_failed' on false
fi

# op = off
if ! is_running; then json_result 0 ok off false; fi
/usr/bin/osascript -e 'tell application "RustDesk" to quit' >/dev/null 2>&1 || true
i=0
while [ "$i" -lt 8 ]; do
  sleep 0.2
  if ! is_running; then json_result 0 ok off false; fi
  i=$((i + 1))
done
pids="$(app_pids)"
if [ -n "$pids" ]; then
  kill $pids 2>/dev/null || true
  sleep 0.4
fi
if is_running; then
  pids="$(app_pids)"
  if [ -n "$pids" ]; then kill -9 $pids 2>/dev/null || true; fi
  sleep 0.3
fi
if is_running; then
  json_result 1 'stop_failed' off true
fi
json_result 0 ok off false
